// SPDX-License-Identifier: MPL-2.0
//! The desktop's most visible surfaces, drawn once each through the bridge
//! and the reference painter: the idle window, a running game, the settings
//! window, a notice, and a sheet of every component. `TOP_UI_DUMP=<dir>`
//! writes each as `design-<scene>.png`, for a person to look at what the
//! design tokens (`top_ui::design`, frontend.md "Design tokens") come to
//! on screen.
#[path = "support/a7800_screens.rs"]
mod a7800_screens;
#[path = "support/md_bios_screen.rs"]
mod md_bios_screen;

use std::{collections::BTreeMap, num::NonZeroU64};

use top_gfx::{
    FrameParams, GfxBackend, PresentRequest, ReadTarget, SourceRef, SurfaceConfig, Vsync,
    reference::Reference,
};
use top_host_api::{FrameRef, PixelFormat, Ratio, TapeKey};
use top_session::MdSettings;
use top_ui::{
    Key, Modifiers, Painter, UiBridge, UiEvent, UiInput,
    accesskit::{Action, ActionRequest, Node, NodeId, Role, Toggled, TreeId, TreeUpdate},
    design::{self, Button, Chip, DARK, Toggle, Tone, ToolButton, space, text},
    game_list::{CartridgeDetails, Game, GameId, LastPlayed, LibraryStatus},
    notice::{Answer, Message, ask},
    settings::{
        AudioOutputPage, DataFolder, MasterVolumePage, PlaybackPage, SettingsEdit, SettingsModel,
        SettingsWindow, ShaderFilePage, VideoPage,
    },
    shell::{
        AudioBand, AudioState, BoardReading, BoardSource, ConsoleReading, ConsoleSwitch, GameVideo,
        GuestCard, Launching, RunningGame, SLOT_COUNT, SavedSlot, Shell, ShellCommand, ShellModel,
        ShellOutput, ShellStatus, SpeedBand, SpeedReading,
    },
};

/// 1000 × 560 points at 1.5 pixels per point.
const SIZE: [u32; 2] = [1500, 840];
const SCALE: f32 = 1.5;
const EMPTY: [Option<SavedSlot<'_>>; SLOT_COUNT] = [None; SLOT_COUNT];

#[derive(Default)]
struct Gallery {
    bridge: UiBridge,
    painter: Painter,
    backend: Reference,
    shell: Shell,
    tick: u32,
    see: bool,
    /// A window other than [`SIZE`], for a small or a narrow one.
    window: Option<[u32; 2]>,
    scale: Option<f32>,
}

struct State {
    tree: TreeUpdate,
    output: ShellOutput,
    pixels: Vec<u8>,
    size: [u32; 2],
}

impl State {
    fn find(&self, role: Role, name: &str) -> Option<(NodeId, &Node)> {
        self.tree.nodes.iter().find_map(|(id, node)| {
            (node.role() == role
                && (node.label() == Some(name)
                    || node.value() == Some(name)
                    || self.tree.nodes.iter().any(|(id, label)| {
                        node.labelled_by().contains(id)
                            && (label.label() == Some(name) || label.value() == Some(name))
                    })))
            .then_some((*id, node))
        })
    }

    fn node(&self, role: Role, name: &str) -> (NodeId, &Node) {
        self.find(role, name)
            .unwrap_or_else(|| panic!("missing {role:?} {name:?}"))
    }

    fn click(&self, role: Role, name: &str) -> UiEvent {
        UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: self.node(role, name).0,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }

    fn dump(&self, scene: &str) {
        assert!(!self.pixels.is_empty(), "{scene} was not rasterised");
        let Some(dir) = std::env::var_os("TOP_UI_DUMP") else {
            return;
        };
        let path = std::path::Path::new(&dir).join(format!("design-{scene}.png"));
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create(path).unwrap()),
            self.size[0],
            self.size[1],
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&self.pixels).unwrap();
    }
}

/// Colour bars, so the game view reads as a picture and not as a panel.
fn picture() -> Vec<u8> {
    const BARS: [u32; 8] = [
        0x00c8_c8c8,
        0x00c8_c832,
        0x0032_c8c8,
        0x0032_c832,
        0x00c8_32c8,
        0x00c8_3232,
        0x0032_32c8,
        0x0018_1818,
    ];
    let mut pixels = Vec::with_capacity(320 * 224 * 4);
    for y in 0..224_u32 {
        for x in 0..320_u32 {
            let bar = BARS[(x / 40) as usize];
            // The lower third is a ramp of the same bar, as a test card has.
            let shade = if y >= 150 { 255 - (y - 150) * 3 } else { 255 };
            let channel = |shift: u32| ((bar >> shift) & 0xff) * shade / 255;
            let colour = channel(16) << 16 | channel(8) << 8 | channel(0);
            pixels.extend_from_slice(&colour.to_ne_bytes());
        }
    }
    pixels
}

impl Gallery {
    /// Rasterise the next pass. Only a pass that is dumped, or whose pixels
    /// are read, needs it: the reference painter is the slow part.
    fn see(&mut self) -> &mut Self {
        self.see = true;
        self
    }

    #[allow(clippy::large_types_passed_by_value)] // The gallery mirrors the shell’s by-value model.
    fn frame(
        &mut self,
        model: ShellModel<'_>,
        events: impl IntoIterator<Item = UiEvent>,
        mut extra: impl FnMut(&mut egui::Ui, &ShellOutput),
    ) -> State {
        let mut output = ShellOutput::default();
        let input = self.input();
        let frame = self.bridge.run(input, events, |ui| {
            output = self.shell.show(ui, model);
            extra(ui, &output);
        });
        let picture = output.video_rect.map(|dst| {
            let aspect = model.game.unwrap().video.unwrap().aspect;
            (dst, aspect)
        });
        let (tree, pixels) = self.render(frame, picture);
        State {
            tree,
            output,
            pixels,
            size: self.window.unwrap_or(SIZE),
        }
    }

    /// A pass with no shell around it.
    fn page(
        &mut self,
        events: impl IntoIterator<Item = UiEvent>,
        draw: impl FnMut(&mut egui::Ui),
    ) -> State {
        let input = self.input();
        let frame = self.bridge.run(input, events, draw);
        let (tree, pixels) = self.render(frame, None);
        State {
            tree,
            output: ShellOutput::default(),
            pixels,
            size: self.window.unwrap_or(SIZE),
        }
    }

    fn input(&mut self) -> UiInput {
        self.tick += 1;
        UiInput {
            size: self.window.unwrap_or(SIZE),
            scale: self.scale.unwrap_or(SCALE),
            time: f64::from(self.tick) / 60.,
            focused: true,
        }
    }

    fn render(
        &mut self,
        frame: top_ui::UiFrame,
        picture: Option<(top_gfx::Rect, Ratio)>,
    ) -> (TreeUpdate, Vec<u8>) {
        let see = std::mem::take(&mut self.see);
        if self.tick == 1 {
            self.backend
                .configure_surface(&SurfaceConfig {
                    size: self.window.unwrap_or(SIZE),
                })
                .unwrap();
        }
        let mut target = self.backend.begin_frame().unwrap();
        if let Some((dst, aspect)) = picture {
            let pixels = self::picture();
            let picture = FrameRef {
                pixels: &pixels,
                width: 320,
                height: 224,
                pitch: 320 * 4,
                format: PixelFormat::Xrgb8888,
                aspect,
                field: None,
            };
            self.backend
                .draw_source(
                    &mut target,
                    SourceRef::Software(picture),
                    dst,
                    None,
                    &FrameParams::default(),
                )
                .unwrap();
        }
        self.painter
            .paint(
                &mut self.backend,
                &mut target,
                frame.pixels_per_point,
                frame.textures,
                if see { &frame.meshes } else { &[] },
                |msg| panic!("{msg}"),
            )
            .unwrap();
        self.backend
            .end_frame(target, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut pixels = Vec::new();
        if see {
            let [width, height] = self.window.unwrap_or(SIZE);
            pixels.resize((width * height * 4) as usize, 0);
            self.backend
                .read_back(ReadTarget::Composed, &mut pixels)
                .unwrap();
        }
        (frame.accessibility.unwrap(), pixels)
    }

    /// The same model twice: panels and modals settle on their second pass.
    #[allow(clippy::large_types_passed_by_value)] // The gallery mirrors the shell’s by-value model.
    fn settled(&mut self, model: ShellModel<'_>) -> State {
        self.frame(model, [], |_, _| {});
        self.see().frame(model, [], |_, _| {})
    }
}

fn library() -> Vec<Game> {
    [
        (
            "Alpine Rally '94",
            "Mega Drive",
            "Europe",
            2_097_152,
            Some("Dec 8"),
        ),
        (
            // Kana and kanji: the bundled fallback draws them on any host.
            "時計じかけの城 メガ",
            "Mega Drive",
            "Japan",
            1_048_576,
            Some("Dec 7"),
        ),
        ("Comet Courier", "32X", "USA", 3_145_728, Some("Dec 5")),
        ("Deep Harbor", "Mega CD", "Japan", 612_368_384, None),
        ("Gear Garden", "Game Gear", "World", 262_144, None),
        (
            "Harvest Hollow",
            "Master System",
            "Europe",
            524_288,
            Some("Nov 30"),
        ),
        ("Iron Lanterns", "Mega Drive", "USA", 4_194_304, None),
        ("Lunar Postman", "Mega Drive", "Japan", 2_097_152, None),
        ("Midnight Kart", "32X", "Europe", 3_145_728, None),
        ("Paper Kingdom", "Master System", "Brazil", 524_288, None),
        ("Quartz Runner", "Mega Drive", "World", 1_048_576, None),
    ]
    .into_iter()
    .zip(0_u64..)
    .map(|((title, system, region, size, played), id)| Game {
        id: GameId(id),
        title: title.into(),
        details: CartridgeDetails {
            publisher: Some("Homebrew".into()),
            year: Some(1994),
            ..CartridgeDetails::default()
        },
        sha1: None,
        system: Some(system.into()),
        catalogue_system: match system {
            "32X" => top_ui::game_list::System::S32x,
            "Mega-CD" | "Mega CD" | "Sega CD" => top_ui::game_list::System::MegaCd,
            "Master System" => top_ui::game_list::System::MasterSystem,
            "Game Gear" => top_ui::game_list::System::GameGear,
            _ => top_ui::game_list::System::MegaDrive,
        },
        region: Some(region.into()),
        size_bytes: Some(size),
        date_added: None,
        favourite: false,
        last_played: played.map(|label| LastPlayed {
            unix_seconds: 1_800_000_000 - i64::try_from(id).unwrap(),
            label: label.into(),
        }),
    })
    .collect()
}

fn gallery() -> Gallery {
    let mut gallery = Gallery::default();
    gallery.shell.library.set_games(library());
    gallery.shell.library.set_status(LibraryStatus {
        folders: 1,
        scanning: false,
    });
    gallery
}

const BOARD: BoardReading<'_> = BoardReading {
    short: "SRAM",
    full: "Sega linear board with 8 KiB of battery-backed SRAM",
    source: BoardSource::Header,
    console: None,
    tape: None,
    pocket: false,
    neogeo: None,
};

fn running<'a>(slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT]) -> ShellModel<'a> {
    ShellModel {
        game: Some(RunningGame {
            id: GameId(1),
            paused: false,
            slot_ready: true,
            debug_stop: false,
            video: Some(GameVideo {
                aspect: Ratio {
                    numerator: 4,
                    denominator: NonZeroU64::new(3).unwrap(),
                },
                native_height: 224,
            }),
            slots,
        }),
        status: ShellStatus {
            speed: Some(SpeedReading {
                ratio: 1.,
                band: SpeedBand::Full,
            }),
            video_backend: Some("OpenGL"),
            audio: Some(AudioState {
                band: AudioBand::Dynamic,
                muted: false,
            }),
            rewind_fields: 600,
            rewind_seconds: Some(10.),
            board: Some(&BOARD),
            ..ShellStatus::default()
        },
        // The full command set: the Player view hides the developer menus.
        audience: top_ui::shell::Audience::Developer,
        ..ShellModel::default()
    }
}

#[test]
fn idle_window_lists_the_library() {
    let mut gallery = gallery();
    let state = gallery.settled(ShellModel::default());
    state.node(Role::Toolbar, "Emulator commands");
    state.node(Role::Button, "Open game");
    // The Player view's idle bar counts the library (UX-A3).
    state.node(Role::Label, "11 games");
    // A row is a table row of the tokens, and the header matches it.
    for name in ["Alpine Rally '94", "Title"] {
        let bounds = state.node(Role::Button, name).1.bounds().unwrap();
        assert!(
            (bounds.height() - f64::from(design::size::ROW)).abs() < 0.5,
            "{name}"
        );
    }
    state.dump("idle");
}

#[test]
fn running_game_shows_toolbar_and_status() {
    let mut gallery = gallery();
    let state = gallery.settled(running(&EMPTY));
    assert!(state.output.video_rect.is_some());
    for chip in ["Speed 100 %", "Video OpenGL", "Audio on", "Slot 1"] {
        state.node(Role::Label, chip);
    }
    // A command that is unavailable says so to a screen reader as well.
    assert!(state.node(Role::Button, "Load state").1.is_disabled());
    state.dump("running");
}

/// The toolbar the player keeps during play (#2120): in its own room above
/// the picture, first with the menu bar over it as play starts, then alone.
#[test]
fn player_keeps_the_toolbar_during_play() {
    let mut gallery = gallery();
    gallery.shell.library.view.toolbar_in_play = true;
    let model = ShellModel {
        audience: top_ui::shell::Audience::Player,
        motion: top_ui::motion::Motion::REDUCED,
        ..running(&EMPTY)
    };
    let starting = gallery.settled(model);
    starting.node(Role::Button, "View");
    starting.dump("toolbar-in-play-menu-bar");
    for _ in 0..180 {
        gallery.frame(model, [], |_, _| {});
    }
    let alone = gallery.see().frame(model, [], |_, _| {});
    alone.node(Role::Toolbar, "Emulator commands");
    assert!(alone.find(Role::Button, "View").is_none());
    assert_eq!(alone.output.video_rect, starting.output.video_rect);
    alone.dump("toolbar-in-play");
}

#[test]
#[allow(clippy::too_many_lines)]
fn settings_sidebar_opens_from_the_toolbar() {
    let mut gallery = gallery();
    let mut window = SettingsWindow::default();
    let options = MdSettings::default();
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let folders = [
        (DataFolder::Root, "/home/player/TopEmu".into()),
        (DataFolder::Saves, "/home/player/TopEmu/Saves".into()),
    ];
    let volume = MasterVolumePage {
        percent: 100,
        muted: false,
        readout: "100% (0 dB)".into(),
    };
    // One driver: read-only text. Two devices and the latencies: menus.
    let output = AudioOutputPage {
        drivers: vec!["pulseaudio".into()],
        driver: String::new(),
        active_driver: "pulseaudio".into(),
        devices: vec!["Speakers".into(), "Headphones".into()],
        device: String::new(),
        latency_choices: vec![0, 10, 20, 40],
        latency_ms: 0,
        buffer_frames: Some(1024),
    };
    let video = VideoPage {
        renderer: "SDL (opengl); OpenGL while a shader preset is on".into(),
        vsync: true,
        vsync_note: None,
        shader_file: Some(ShaderFilePage {
            path: Some("/shaders/mine.slangp".into()),
            error: Some("Line 3 is wrong.".into()),
        }),
        ..VideoPage::default()
    };
    let model = SettingsModel {
        options: &options,
        running_options: None,
        systems: top_ui::game_list::System::CATALOG,
        game_system: None,
        video: Some(&video),
        audio_output: Some(&output),
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Player,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        folders: Some(&folders),
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        cartridge: None,
        playback: Some(PlaybackPage {
            rewind_enabled: true,
            rewind_seconds: 10,
            maximum_seconds: 60,
            rewind_mib: 512,
            memory_choices: &[128, 256, 512, 1024, 2048, 4096],
            rewind_line: top_ui::settings::RewindLine::Full { used_mib: 140 },
            fast_forward_speed: Some(4),
            rewind_controller: None,
        }),
        solar_light: None,
        master_volume: Some(volume),
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
        let mut shell = std::mem::take(&mut gallery.shell);
        let state = gallery.page(events, |ui| {
            let _ = window.show(ui, &model);
            let output = shell.show(ui, ShellModel::default());
            if let Some(opener) = &output.settings_opener {
                window.open_global(opener);
            }
        });
        gallery.shell = shell;
        state
    };
    let idle = draw(&mut gallery, vec![]);
    draw(
        &mut gallery,
        vec![idle.click(Role::Button, "Open settings")],
    );
    draw(&mut gallery, vec![]);
    let open = draw(gallery.see(), vec![]);
    open.node(Role::Pane, "Settings");
    assert!(open.find(Role::Dialog, "Settings").is_none());
    open.node(Role::Button, "Done");
    open.dump("settings");

    // A schema page: rows of toggles and menus.
    draw(
        &mut gallery,
        vec![open.click(Role::DisclosureTriangle, "Audio")],
    );
    draw(&mut gallery, vec![]);
    let audio = draw(gallery.see(), vec![]);
    audio.node(Role::CheckBox, "Mute");
    // A single available driver is information, not a one-item menu.
    assert!(audio.find(Role::ComboBox, "Driver").is_none());
    audio.node(Role::Label, "pulseaudio");
    audio.node(Role::ComboBox, "Output device");
    audio.node(Role::ComboBox, "Latency");
    audio.dump("settings-audio");

    // The renderer is read-only; VSync is a toggle.
    draw(
        &mut gallery,
        vec![audio.click(Role::DisclosureTriangle, "Video")],
    );
    draw(&mut gallery, vec![]);
    let shown = draw(gallery.see(), vec![]);
    assert!(shown.find(Role::ComboBox, "Renderer").is_none());
    shown.node(Role::Label, &video.renderer);
    shown.node(Role::CheckBox, "VSync");
    shown.node(Role::ComboBox, "Auto HDR");

    // The custom shader preset: its file, its error and its buttons.
    shown.node(Role::Label, "/shaders/mine.slangp");
    shown.node(Role::Label, "Line 3 is wrong.");
    draw(
        &mut gallery,
        vec![shown.click(Role::Button, "Choose file…")],
    );
    draw(&mut gallery, vec![shown.click(Role::Button, "Clear")]);
    let edits = window.take_edits();
    assert!(
        matches!(
            &edits[..],
            [
                SettingsEdit::BrowseShaderFile,
                SettingsEdit::ClearShaderFile
            ]
        ),
        "{edits:?}"
    );

    // Calibration remains available on an SDR fallback, with the actual
    // output shown beside the saved preference.
    let active = VideoPage {
        hdr: top_gfx::hdr::HdrSettings {
            mode: top_gfx::hdr::AutoHdrMode::Balanced,
            paper_white_nits: Some(220),
            peak_nits: None,
        },
        hdr_note: Some("SDR fallback".into()),
        ..video.clone()
    };
    let calibrated = SettingsModel {
        video: Some(&active),
        ..model
    };
    let state = gallery.page([], |ui| {
        let _ = window.show(ui, &calibrated);
    });
    state.node(Role::ComboBox, "Paper white");
    state.node(Role::ComboBox, "Peak brightness");
    state.node(Role::Label, "SDR fallback");
}

#[test]
fn notice_leads_with_its_action() {
    let mut gallery = gallery();
    let lines = vec![
        "This cartridge uses a save chip or save memory layout, which its header does not \
         fully describe, and TopEmu does not guess a board. Choose a cartridge board \
         in this game's settings."
            .to_owned(),
    ];
    let message = Message {
        title: "\u{201c}Synthetic.md\u{201d} did not start",
        lines: &lines,
        detail: Some("MdLoadError::NeedsBoardProfile(SaveDeclaration)"),
        action: Some("Choose a cartridge board…"),
        secondary: None,
        dismiss: None,
    };
    let mut answer = None;
    let model = running(&EMPTY);
    for _ in 0..2 {
        gallery.frame(model, [], |ui, _| answer = Some(ask(ui, &message)));
    }
    let shown = gallery
        .see()
        .frame(model, [], |ui, _| answer = Some(ask(ui, &message)));
    assert!(matches!(answer, Some(Answer::Open)));
    shown.node(Role::Dialog, message.title);
    assert_eq!(
        shown.tree.focus,
        shown.node(Role::Button, "Choose a cartridge board…").0
    );
    shown.node(Role::Button, "Done");
    shown.dump("modal");
}

/// The row's accessible description, which carries the loading state.
fn description<'a>(state: &'a State, name: &str) -> &'a str {
    state.node(Role::Button, name).1.description().unwrap_or("")
}

#[test]
fn a_launch_shows_loading_on_its_entry_and_in_the_status_bar() {
    use top_ui::game_list::ViewMode;

    let mut gallery = gallery();
    let launching = |elapsed| {
        Some(Launching {
            title: "Comet Courier".into(),
            game: Some(GameId(2)),
            elapsed,
            cloud_file: None,
        })
    };
    let model = ShellModel::default();
    let idle = gallery.settled(model);
    let count_labels = |s: &State| {
        s.tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Label && n.value() == Some("11 games"))
            .count()
    };
    assert_eq!(count_labels(&idle), 2, "status bar and library count");
    // Under a second: no counter yet.
    gallery.shell.set_launching(launching(0.2));
    let state = gallery.settled(model);
    state.node(Role::Label, "Loading Comet Courier…");
    assert_eq!(
        count_labels(&state),
        1,
        "status bar count replaced by loading"
    );
    assert!(description(&state, "Comet Courier").starts_with("Loading Comet Courier…"));
    assert!(!description(&state, "Alpine Rally '94").contains("Loading"));
    // Past a second, whole seconds.
    gallery.shell.set_launching(launching(3.6));
    let state = gallery.settled(model);
    state.node(Role::Label, "Loading Comet Courier… 3 s");
    state.dump("launching");

    // A file that is only in the cloud is named, and the player can give up.
    gallery.shell.set_launching(Some(Launching {
        cloud_file: Some("Comet Courier.chd".into()),
        ..launching(75.).unwrap()
    }));
    let state = gallery.settled(model);
    state.node(
        Role::Label,
        "Loading Comet Courier… 75 s, downloading Comet Courier.chd from the cloud",
    );
    state.dump("launching-cloud");
    let click = state.click(Role::Button, "Cancel launch");
    let clicked = gallery.frame(model, [click], |_, _| {});
    assert!(
        clicked
            .output
            .commands
            .contains(&ShellCommand::CancelLaunch),
        "{:?}",
        clicked.output.commands
    );

    gallery.shell.library.view.mode = ViewMode::Grid;
    let grid = gallery.settled(model);
    assert!(description(&grid, "Comet Courier").starts_with("Loading Comet Courier…"));
    grid.dump("launching-grid");

    // The host's answer clears it: the game runs, or a dialog explains.
    gallery.shell.library.view.mode = ViewMode::Table;
    gallery.shell.set_launching(None);
    let idle = gallery.settled(model);
    idle.node(Role::Label, "11 games");
    assert!(!description(&idle, "Comet Courier").contains("Loading"));
}

/// The notice a launch failure is shown in, with a missing-file Problem's
/// words: summary first, technical detail under it and in its description,
/// and the idle status bar behind it. The host's wiring from each failure
/// to this notice is tested in top-app.
#[test]
fn failure_notice_shows_summary_and_technical_detail() {
    let mut gallery = gallery();
    let lines = vec!["The file is no longer there. It may have been moved or renamed.".to_owned()];
    let message = Message {
        title: "\u{201c}Comet Courier\u{201d} did not start",
        lines: &lines,
        detail: Some("No such file or directory (os error 2)"),
        action: None,
        secondary: None,
        dismiss: None,
    };
    let model = ShellModel::default();
    for _ in 0..2 {
        gallery.frame(model, [], |ui, _| {
            let _ = ask(ui, &message);
        });
    }
    let shown = gallery.see().frame(model, [], |ui, _| {
        let _ = ask(ui, &message);
    });
    let dialog = shown.node(Role::Dialog, message.title).1;
    assert_eq!(
        dialog.description(),
        Some("Technical detail: No such file or directory (os error 2)")
    );
    shown.node(Role::Button, "Done");
    shown.node(Role::Label, "11 games");
    shown.dump("launch-failed");
}

#[test]
fn a_missing_file_still_launches_so_the_host_can_say_why() {
    let mut gallery = gallery();
    let mut games = library();
    games[3].title = "Deep Harbor (file missing)".into();
    games[3].details.missing = true;
    gallery.shell.library.set_games(games);
    let model = ShellModel::default();
    let idle = gallery.settled(model);
    let click = idle.click(Role::Button, "Deep Harbor (file missing)");
    let clicked = gallery.frame(model, [click], |_, _| {});
    assert!(
        clicked
            .output
            .commands
            .contains(&ShellCommand::Launch(GameId(3))),
        "{:?}",
        clicked.output.commands
    );
    // Marked in the same pass as the click, before the host answers.
    assert_eq!(gallery.shell.library.launching(), Some(GameId(3)));
    assert!(description(&clicked, "Deep Harbor (file missing)").starts_with("Loading"));
}

/// Every component on one page, in its states.
#[derive(Default)]
struct Sheet {
    presses: Vec<&'static str>,
    on: bool,
    off: bool,
}

impl Sheet {
    fn draw(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            design::comfortable(ui);
            ui.label(text::heading("Design tokens"));
            ui.add_space(space::MD);
            ui.columns(2, |columns| {
                self.controls(&mut columns[0]);
                Self::surfaces(&mut columns[1]);
            });
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.label(text::label("Buttons"));
        ui.horizontal(|ui| {
            for button in [
                Button::primary("Primary"),
                Button::secondary("Secondary"),
                Button::ghost("Ghost"),
                Button::danger("Danger"),
            ] {
                if ui.add(button).clicked() {
                    self.presses.push("button");
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add_enabled(false, Button::primary("Unavailable"));
            ui.add_enabled(false, Button::secondary("Unavailable too"));
            let _ = ui.add(Button::secondary("Small").small());
        });
        design::divider(ui, space::MD);

        ui.label(text::label("Toolbar commands"));
        ui.horizontal(|ui| {
            let dot = |ui: &egui::Ui, center, color| {
                ui.painter().circle_filled(center, 8., color);
            };
            ToolButton::new("Command").show(ui, dot);
            ToolButton::new("Switched on").selected(true).show(ui, dot);
            ui.add_enabled_ui(false, |ui| ToolButton::new("Unavailable").show(ui, dot));
        });
        design::divider(ui, space::MD);

        ui.label(text::label("Status chips"));
        ui.horizontal(|ui| {
            for (label, tone) in [
                ("Speed 100 %", Tone::Neutral),
                ("Paused", Tone::Accent),
                ("Saved", Tone::Success),
                ("Audio slowed", Tone::Warning),
                ("Save RAM: 1 failed write", Tone::Danger),
            ] {
                Chip::new(label, tone).show(ui);
            }
        });
        // The same, as tags inside a table row.
        ui.horizontal(|ui| {
            for label in ["Mega Drive", "32X", "JP", "US"] {
                Chip::new(label, Tone::Neutral).small().show(ui);
            }
            Chip::new("Disc", Tone::Accent).small().show(ui);
        });
        design::divider(ui, space::MD);

        ui.label(text::label("Settings rows"));
        for (name, on, help) in [
            ("Rewind", &mut self.on, "Applies immediately."),
            ("Integer scaling", &mut self.off, "Updates video output."),
        ] {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(180., design::size::CONTROL),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(180.);
                        ui.label(text::label(name));
                    },
                );
                let caption = if *on { "On" } else { "Off" };
                let toggle = ui.add(Toggle::new(on, caption));
                ui.ctx()
                    .accesskit_node_builder(toggle.id, |node| node.set_label(name));
            });
            ui.label(text::help(help));
        }
    }

    fn surfaces(ui: &mut egui::Ui) {
        ui.label(text::label("Type"));
        ui.label(text::heading("Heading: a window or a dialog"));
        ui.label(text::title("Title: a page or a section"));
        ui.label(text::label("Label: the name of a row"));
        ui.label("Body: what the row says, in a player's words.");
        ui.label(text::help("Help: one quiet line under a control."));
        design::divider(ui, space::MD);

        ui.label(text::label("Card and toasts"));
        design::card().show(ui, |ui| {
            ui.label(text::label("時計じかけの城 メガ"));
            ui.label(text::help("Mega Drive · Japan · 1.00 MiB"));
        });
        ui.add_space(space::SM);
        ui.horizontal(|ui| {
            design::toast(Tone::Neutral).show(ui, |ui| ui.label("Saved slot 3"));
            design::toast(Tone::Warning).show(ui, |ui| ui.label("Shader turned off"));
            design::toast(Tone::Danger).show(ui, |ui| ui.label("Save failed"));
        });
        design::divider(ui, space::MD);

        ui.label(text::label("Palette"));
        for row in [
            [
                ("sunken", DARK.sunken),
                ("panel", DARK.panel),
                ("surface", DARK.surface),
                ("raised", DARK.raised),
                ("hover", DARK.hover),
                ("pressed", DARK.pressed),
            ],
            [
                ("accent", DARK.accent),
                ("accent text", DARK.accent_text),
                ("danger", DARK.danger),
                ("warning", DARK.warning_text),
                ("success", DARK.success_text),
                ("focus", DARK.focus),
            ],
        ] {
            ui.horizontal(|ui| {
                for (name, color) in row {
                    ui.vertical(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(64., 28.), egui::Sense::hover());
                        ui.painter().rect(
                            rect,
                            design::radius::MD,
                            color,
                            design::hairline(),
                            egui::StrokeKind::Inside,
                        );
                        ui.label(text::help(name));
                    });
                }
            });
        }
    }
}

fn press(key: Key) -> [UiEvent; 2] {
    [true, false].map(|pressed| UiEvent::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    })
}

/// How many pixels along a widget's edge are the focus ring's colour.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn ring_pixels(state: &State, role: Role, name: &str) -> usize {
    let bounds = state.node(role, name).1.bounds().unwrap();
    let scale = f64::from(SCALE);
    let y = (f64::midpoint(bounds.y0, bounds.y1) * scale) as u32;
    let focus = DARK.focus.to_array();
    ((bounds.x0 * scale) as u32..(bounds.x0 * scale) as u32 + 4)
        .filter(|x| {
            let at = ((y * state.size[0] + x) * 4) as usize;
            state.pixels[at..at + 3] == focus[..3]
        })
        .count()
}

#[test]
fn components_keep_their_roles_and_their_keys() {
    let mut gallery = Gallery::default();
    let mut sheet = Sheet {
        on: true,
        ..Sheet::default()
    };
    gallery.page([], |ui| sheet.draw(ui));
    let shown = gallery.see().page([], |ui| sheet.draw(ui));
    shown.dump("components");
    for name in ["Primary", "Secondary", "Ghost", "Danger", "Small"] {
        assert!(!shown.node(Role::Button, name).1.is_disabled(), "{name}");
    }
    assert!(shown.node(Role::Button, "Unavailable").1.is_disabled());
    for chip in ["Speed 100 %", "Paused", "Save RAM: 1 failed write"] {
        shown.node(Role::Label, chip);
    }
    let toggled = |state: &State, name| state.node(Role::CheckBox, name).1.toggled();
    assert_eq!(toggled(&shown, "Rewind"), Some(Toggled::True));
    assert_eq!(toggled(&shown, "Integer scaling"), Some(Toggled::False));
    assert_eq!(ring_pixels(&shown, Role::Button, "Primary"), 0);

    // Tab reaches the first button and draws the ring on it; Enter presses
    // it; a screen reader's click presses another.
    gallery.page(press(Key::Tab), |ui| sheet.draw(ui));
    let focused = gallery.see().page([], |ui| sheet.draw(ui));
    assert_eq!(focused.tree.focus, focused.node(Role::Button, "Primary").0);
    assert!(ring_pixels(&focused, Role::Button, "Primary") >= 2);
    focused.dump("components-focus");
    gallery.page(press(Key::Enter), |ui| sheet.draw(ui));
    assert_eq!(sheet.presses, ["button"]);
    gallery.page([focused.click(Role::Button, "Danger")], |ui| sheet.draw(ui));
    assert_eq!(sheet.presses, ["button", "button"]);

    // A switch is a check box to a screen reader and to the keyboard.
    let flip = focused.click(Role::CheckBox, "Integer scaling");
    gallery.page([flip], |ui| sheet.draw(ui));
    assert!(sheet.off);
    let flipped = gallery.page([], |ui| sheet.draw(ui));
    assert_eq!(toggled(&flipped, "Integer scaling"), Some(Toggled::True));
    let request = |action| {
        UiEvent::Accessibility(ActionRequest {
            action,
            target_node: flipped.node(Role::CheckBox, "Rewind").0,
            target_tree: TreeId::ROOT,
            data: None,
        })
    };
    gallery.page([request(Action::Focus)], |ui| sheet.draw(ui));
    gallery.page(press(Key::Space), |ui| sheet.draw(ui));
    assert!(!sheet.on);
    let ringed = gallery.see().page([], |ui| sheet.draw(ui));
    assert!(ring_pixels(&ringed, Role::CheckBox, "Rewind") >= 2);
}

#[test]
fn first_run_asks_for_a_folder() {
    let mut gallery = Gallery::default();
    let state = gallery.settled(ShellModel::default());
    state.node(Role::Button, "Add folder…");
    state.dump("first-run");
}

#[test]
fn menus_open_from_the_bar() {
    let model = running(&EMPTY);
    for (title, item, scene) in [
        ("Game", "State slots…", "menu-system"),
        ("View", "Fullscreen", "menu-view"),
    ] {
        let mut gallery = gallery();
        let bar = gallery.frame(model, [], |_, _| {});
        gallery.frame(model, [bar.click(Role::Button, title)], |_, _| {});
        // A menu fades in over a few passes.
        for _ in 0..10 {
            gallery.frame(model, [], |_, _| {});
        }
        let open = gallery.see().frame(model, [], |_, _| {});
        let (_, item) = open.node(Role::MenuItem, item);
        let item = item.bounds().unwrap();
        assert!(
            item.height() >= f64::from(design::size::MENU_ITEM),
            "{title}"
        );
        // A check box starts where the other items' text does.
        open.dump(scene);
        if title == "View" {
            let (_, check) = open.node(Role::MenuItemCheckBox, "Toolbar");
            let check = check.bounds().unwrap();
            let inset = check.x0 - item.x0;
            assert!((inset - f64::from(space::MD)).abs() < 0.5, "{inset}");
            // The row is the target, not only the box and its word: a
            // click at the row's right end switches the toolbar off.
            assert!((check.x1 - item.x1).abs() < 0.5, "{check:?} {item:?}");
            #[allow(clippy::cast_possible_truncation)]
            let pos = [
                (item.x1 - 4.) as f32 * SCALE,
                f64::midpoint(check.y0, check.y1) as f32 * SCALE,
            ];
            let button = |pressed| UiEvent::PointerButton {
                pos,
                button: top_ui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            gallery.frame(model, [UiEvent::PointerMoved(pos), button(true)], |_, _| {});
            gallery.frame(model, [button(false)], |_, _| {});
            let closed = gallery.frame(model, [], |_, _| {});
            assert!(closed.find(Role::Toolbar, "Emulator commands").is_none());
        }
    }
}

#[test]
fn the_system_menu_fits_at_the_default_window_size() {
    // The desktop starts at 1152 × 720 points.
    let mut gallery = Gallery {
        window: Some([1728, 1080]),
        ..gallery()
    };
    let model = running(&EMPTY);
    let bar = gallery.frame(model, [], |_, _| {});
    gallery.frame(model, [bar.click(Role::Button, "Game")], |_, _| {});
    for _ in 0..10 {
        gallery.frame(model, [], |_, _| {});
    }
    let open = gallery.frame(model, [], |_, _| {});
    open.node(Role::MenuItem, "Quit");
    assert!(
        open.tree
            .nodes
            .iter()
            .all(|(_, node)| node.role() != Role::ScrollBar)
    );
}

#[test]
fn a_menu_scrolls_in_a_window_shorter_than_it() {
    // 800 × 240 points: the Game menu's items need more.
    let mut gallery = Gallery {
        window: Some([1200, 360]),
        ..gallery()
    };
    let height = 240.;
    let model = running(&EMPTY);
    let bar = gallery.frame(model, [], |_, _| {});
    gallery.frame(model, [bar.click(Role::Button, "Game")], |_, _| {});
    for _ in 0..10 {
        gallery.frame(model, [], |_, _| {});
    }
    let open = gallery.see().frame(model, [], |_, _| {});
    let bounds = |state: &State, name| state.node(Role::MenuItem, name).1.bounds().unwrap();
    assert!(bounds(&open, "Open game…").y1 <= height);
    assert!(
        bounds(&open, "Quit").y0 >= height,
        "the test needs a menu that does not fit"
    );
    assert!(
        open.tree
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::ScrollBar)
    );
    open.dump("menu-small-window");
    // The last item takes the keyboard and comes into view.
    let focus = UiEvent::Accessibility(ActionRequest {
        action: Action::Focus,
        target_node: open.node(Role::MenuItem, "Quit").0,
        target_tree: TreeId::ROOT,
        data: None,
    });
    gallery.frame(model, [focus], |_, _| {});
    // The scroll is animated over a few passes.
    for _ in 0..30 {
        gallery.frame(model, [], |_, _| {});
    }
    let scrolled = gallery.see().frame(model, [], |_, _| {});
    scrolled.dump("menu-small-window-end");
    assert_eq!(scrolled.tree.focus, scrolled.node(Role::MenuItem, "Quit").0);
    let quit = bounds(&scrolled, "Quit");
    assert!(quit.y0 >= 0. && quit.y1 <= height, "{quit:?}");
}

#[test]
fn a_dialog_wraps_its_buttons_in_a_narrow_window() {
    use top_ui::notice::{MdPlusAnswer, mdplus_pairing};
    // 400 points wide: the three buttons need about 455 in one row.
    let mut gallery = Gallery {
        window: Some([600, 600]),
        ..Gallery::default()
    };
    let width = 400.;
    let mut answer = None;
    let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
        gallery.page(events, |ui| {
            if let Some(chosen) = mdplus_pairing(ui, "Concert", "Concert.cue") {
                answer = Some(chosen);
            }
        })
    };
    draw(&mut gallery, vec![]);
    draw(&mut gallery, vec![]);
    let shown = draw(gallery.see(), vec![]);
    shown.dump("modal-narrow");
    let names = [
        "Play with MD+ music",
        "Play without",
        "Choose a different pack…",
    ];
    let bounds = |state: &State, name| state.node(Role::Button, name).1.bounds().unwrap();
    for name in names {
        let button = bounds(&shown, name);
        assert!(button.x0 >= 0. && button.x1 <= width, "{name}: {button:?}");
    }
    // The primary button keeps the right end of the first line, and the
    // one that did not fit is on a line of its own below.
    assert!(bounds(&shown, "Play without").x1 <= bounds(&shown, names[0]).x0);
    assert!(bounds(&shown, names[2]).y0 >= bounds(&shown, names[0]).y1);
    // Tab follows the order the buttons were added in.
    assert_eq!(shown.tree.focus, shown.node(Role::Button, names[0]).0);
    for name in [names[1], names[2], names[0]] {
        draw(&mut gallery, press(Key::Tab).to_vec());
        let state = draw(&mut gallery, vec![]);
        assert_eq!(state.tree.focus, state.node(Role::Button, name).0, "{name}");
    }
    // Down reaches the wrapped button from the row above it.
    draw(&mut gallery, press(Key::ArrowDown).to_vec());
    let below = draw(&mut gallery, vec![]);
    assert_eq!(below.tree.focus, below.node(Role::Button, names[2]).0);
    draw(&mut gallery, press(Key::Enter).to_vec());
    assert_eq!(answer, Some(MdPlusAnswer::Choose));
}

#[test]
fn a_chip_takes_the_focus_for_a_screen_reader_only() {
    let supports_focus = |reader: bool| {
        let mut gallery = Gallery::default();
        let mut draw = |ui: &mut egui::Ui| {
            ui.ctx()
                .options_mut(|options| options.screen_reader = reader);
            egui::CentralPanel::default().show(ui, |ui| {
                Chip::new("Audio slowed", Tone::Warning).show(ui);
            });
        };
        gallery.page([], &mut draw);
        let state = gallery.page([], &mut draw);
        let (id, chip) = state.node(Role::Label, "Audio slowed");
        let focusable = chip.supports_action(Action::Focus);
        // And the request is honoured, as it is for egui's own label.
        let focus = UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        });
        gallery.page([focus], &mut draw);
        let after = gallery.page([], &mut draw);
        (focusable, after.tree.focus == id)
    };
    assert_eq!(supports_focus(true), (true, true));
    assert_eq!(supports_focus(false), (false, false));
}

#[test]
fn japanese_titles_have_glyphs_without_a_system_font() {
    let ctx = egui::Context::default();
    design::install(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        for font in [
            text::regular(text::BASE),
            text::semibold(text::BASE),
            egui::FontId::monospace(text::BASE),
        ] {
            // Kana, level 1 and level 2 kanji of JIS X 0208, full-width forms.
            for title in [
                "メガドライブ",
                "ぷよぷよ通",
                "鋼鉄帝国",
                "三國志",
                "ＳＥＧＡ！",
            ] {
                assert!(
                    ui.fonts_mut(|fonts| fonts.has_glyphs(&font, title)),
                    "{title} in {font:?}"
                );
            }
        }
    });
    output.textures_delta.clear();
}

/// UX-A1: the Developer view's guest diagnostic is a toast over the game,
/// not a modal. It leads with Copy prompt; Close is beside it.
#[test]
fn guest_toast_leads_with_copy_prompt() {
    use top_host_api::guest::{PLAYER_BODY, PLAYER_TITLE, PROMPT_OFFER};
    let mut gallery = gallery();
    let model = running(&EMPTY);
    let card = GuestCard {
        title: "RV set while running from the $88xxxx window".into(),
        body: "The code at $880200 set RV while the 68000 was running from the $88xxxx \
               cartridge window. With RV set the adapter unmaps that window, so the next \
               instruction is fetched from open bus. Copy the routine to work RAM and run \
               it from there before setting RV."
            .into(),
        prompt: "Platform: Sega 32X cartridge, 68000 (Mega Drive) side.".into(),
    };
    gallery.frame(model, [], |_, _| {});
    gallery.shell.show_guest_diagnostic(GameId(1), card.clone());
    gallery.frame(model, [], |_, _| {});
    let developer = gallery.see().frame(model, [], |_, _| {});
    assert!(developer.find(Role::Dialog, PLAYER_TITLE).is_none());
    assert!(developer.find(Role::Dialog, &card.title).is_none());
    assert!(developer.find(Role::Label, PLAYER_BODY).is_none());
    developer.node(Role::Label, &card.title);
    developer.node(Role::Label, &card.body);
    developer.node(Role::Label, PROMPT_OFFER);
    let edge = |state: &State, name| state.node(Role::Button, name).1.bounds().unwrap();
    assert!(edge(&developer, "Copy prompt").x1 <= edge(&developer, "Close").x0);
    developer.dump("guest-toast");

    gallery.frame(
        model,
        [developer.click(Role::Button, "Copy prompt")],
        |_, _| {},
    );
    let copied = gallery.see().frame(model, [], |_, _| {});
    copied.node(Role::Label, "Copied");
    copied.dump("guest-copied");
}

#[test]
#[allow(clippy::too_many_lines)] // One settings fixture exercises availability and integrity.
fn svp_clock_row_is_per_game_svp_only_and_integrity_locked() {
    use top_host_api::{OptionCategory, OptionDef, OptionSet};
    use top_ui::settings::{ApplySetting, CartridgeCoprocessor, CartridgePage};

    struct Options([OptionDef; 1], [OptionCategory; 1]);
    impl OptionSet for Options {
        fn schema(&self) -> &[OptionDef] {
            &self.0
        }
        fn categories(&self) -> &[OptionCategory] {
            &self.1
        }
        fn value(&self, _: &str) -> Option<&str> {
            Some("1")
        }
    }
    let options = Options(
        [top_session::svp_clock_option()],
        [OptionCategory {
            key: "hacks".into(),
            label: "Hacks".into(),
            description: "Hacks".into(),
        }],
    );
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    for (game, svp, locked) in [
        (false, true, false),
        (true, false, false),
        (true, true, false),
        (true, true, true),
    ] {
        let mut gallery = gallery();
        let mut window = SettingsWindow::default();
        let cartridge = CartridgePage {
            coprocessor: svp.then_some(CartridgeCoprocessor::Svp),
            ..CartridgePage::default()
        };
        let model = SettingsModel {
            options: &options,
            running_options: None,
            systems: &[top_ui::game_list::System::MegaDrive],
            game_system: Some(top_ui::game_list::System::MegaDrive),
            video: None,
            audio_output: None,
            guest_diagnostics: None,
            audience: top_ui::shell::Audience::Player,
            show_enhanced_psg: false,
            shared_console_note: None,
            shared_controls_note: None,
            system_note: None,
            global: &global,
            per_game: &per_game,
            running_game: Some("vr"),
            integrity_mode: locked,
            cartridge: Some(&cartridge),
            folders: None,
            library: None,
            bios: None,
            controls: None,
            hotkeys: None,
            playback: None,
            solar_light: None,
            master_volume: None,
            audio_latency: None,
            save_diagnostic_logs: None,
            console_window: None,
            enhanced_psg_running: None,
            ngcd_card_prep: None,
            achievements: None,
            libretro: None,
        };
        let mut changes = Vec::new();
        let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
            gallery.page(events, |ui| {
                let opener = ui.button("Open");
                if !window.is_open() {
                    if game {
                        window.open_game(&opener, "vr".into(), "Virtua Racing".into());
                    } else {
                        window.open_global(&opener);
                    }
                }
                changes.extend(window.show(ui, &model));
            })
        };
        draw(&mut gallery, vec![]);
        let state = draw(&mut gallery, vec![]);
        let state =
            if let Some((id, _)) = state.find(Role::DisclosureTriangle, "Accuracy workarounds") {
                draw(
                    &mut gallery,
                    vec![UiEvent::Accessibility(ActionRequest {
                        action: Action::Click,
                        target_node: id,
                        target_tree: TreeId::ROOT,
                        data: None,
                    })],
                );
                draw(&mut gallery, vec![])
            } else {
                state
            };
        let control = state.find(Role::ComboBox, "SVP clock multiplier");
        if !game || !svp {
            assert!(control.is_none());
            continue;
        }
        let (id, node) = control.unwrap();
        assert_eq!(node.is_disabled(), locked);
        draw(
            &mut gallery,
            vec![UiEvent::Accessibility(ActionRequest {
                action: Action::Click,
                target_node: id,
                target_tree: TreeId::ROOT,
                data: None,
            })],
        );
        let menu = draw(&mut gallery, vec![]);
        if locked {
            assert!(menu.find(Role::Button, "4×").is_none());
        } else {
            let pick = menu.click(Role::Button, "4×");
            draw(&mut gallery, vec![pick]);
        }
        assert_eq!(changes.len(), usize::from(!locked));
        if let Some(change) = changes.first() {
            assert_eq!(change.game.as_deref(), Some("vr"));
            assert_eq!(change.key, top_session::SVP_CLOCK_KEY);
            assert_eq!(change.value.as_deref(), Some("4"));
            assert_eq!(change.apply, ApplySetting::NextStart);
        }
    }
}

#[test]
fn library_systems_rail_and_drawer_use_the_real_shell() {
    use top_ui::{Key, Modifiers};
    let mut gallery = gallery();
    gallery.shell.library.view.details_open = false;
    let model = ShellModel::default();
    let open = gallery.settled(model);
    open.node(Role::Button, "Collapse systems sidebar");
    open.dump("systems-open");
    assert!(gallery.shell.library.view.systems_open);

    let narrow = [1110, 960];
    gallery.window = Some(narrow);
    gallery
        .backend
        .configure_surface(&SurfaceConfig { size: narrow })
        .unwrap();
    let rail = gallery.settled(model);
    rail.node(Role::Button, "Open systems sidebar");
    let all = rail.node(Role::Button, "All Games, 11 games").0;
    rail.node(Role::Button, "Sega - 32X, 2 games");
    rail.dump("systems-rail");
    assert!(gallery.shell.library.view.systems_open);

    gallery.frame(
        model,
        [rail.click(Role::Button, "Open systems sidebar")],
        |_, _| {},
    );
    let drawer = gallery.settled(model);
    drawer.dump("systems-drawer");
    let focused = drawer.tree.focus;
    // The drawer gets a different stable ID from the underlying rail.
    assert_ne!(focused, all);
    let node = drawer
        .tree
        .nodes
        .iter()
        .find(|(id, _)| *id == focused)
        .unwrap();
    assert_eq!(
        node.1.label(),
        Some("All Games, 11 games"),
        "drawer focus role: {:?}",
        node.1.role()
    );
    for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
        let tab = [true, false].map(|pressed| UiEvent::Key {
            key: Key::Tab,
            physical_key: Some(Key::Tab),
            pressed,
            repeat: false,
            modifiers,
        });
        gallery.frame(model, tab, |_, _| {});
        let state = gallery.settled(model);
        assert_eq!(state.tree.focus, focused);
    }
    gallery.frame(
        model,
        [true, false].map(|pressed| UiEvent::PadKey {
            key: Key::Enter,
            pressed,
            modifiers: Modifiers::NONE,
        }),
        |_, _| {},
    );
    let closed = gallery.settled(model);
    assert_eq!(
        closed.tree.focus,
        closed.node(Role::Button, "Alpine Rally '94").0
    );
    assert!(gallery.shell.library.view.systems_open);
    gallery.window = None;
    gallery
        .backend
        .configure_surface(&SurfaceConfig { size: SIZE })
        .unwrap();
    gallery
        .frame(model, [], |_, _| {})
        .node(Role::Button, "Collapse systems sidebar");
    let toggle = [true, false].map(|pressed| UiEvent::Key {
        key: Key::B,
        physical_key: Some(Key::B),
        pressed,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    gallery.frame(model, toggle, |_, _| {});
    let folded = gallery.frame(model, [], |_, _| {});
    folded.node(Role::Button, "Open systems sidebar");
    assert!(!gallery.shell.library.view.systems_open);
}

#[test]
fn library_zero_count_systems_dim_without_disappearing() {
    use top_ui::{Key, Modifiers, game_list::System};

    let mut gallery = gallery();
    gallery.shell.library.view.details_open = false;
    let model = ShellModel::default();
    let open = gallery.settled(model);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let system_dot = |state: &State, label: &str| {
        let bounds = state.node(Role::Button, label).1.bounds().unwrap();
        let scale = f64::from(SCALE);
        let x = ((bounds.x0 + f64::from(design::space::LG + 4.)) * scale).round() as usize;
        let y = (f64::midpoint(bounds.y0, bounds.y1) * scale).round() as usize;
        let i = (y * state.size[0] as usize + x) * 4;
        <[u8; 4]>::try_from(&state.pixels[i..i + 4]).unwrap()
    };
    let color = top_ui::game_list::system_color(System::S32x);
    assert_eq!(system_dot(&open, "Sega - 32X, 2 games"), color.to_array());

    let search = [true, false].map(|pressed| UiEvent::Key {
        key: Key::F,
        physical_key: Some(Key::F),
        pressed,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    gallery.frame(model, search, |_, _| {});
    gallery.frame(model, [UiEvent::Text("Lunar".into())], |_, _| {});
    let filtered = gallery.settled(model);
    let zero = "Sega - 32X, 0 games";
    let dimmed = design::DARK.surface.lerp_to_gamma(color, 0.45);
    assert_eq!(system_dot(&filtered, zero), dimmed.to_array());
    assert!(
        filtered
            .node(Role::Button, zero)
            .1
            .supports_action(Action::Click)
    );
}

#[test]
fn library_hints_follow_controller_focus_and_hide_for_pointer_input() {
    use top_ui::{Key, Modifiers};

    let mut gallery = gallery();
    let model = ShellModel::default();
    let open = gallery.settled(model);
    let game = open.node(Role::Button, "Alpine Rally '94").0;
    let focus = UiEvent::Accessibility(ActionRequest {
        action: Action::Focus,
        target_node: game,
        target_tree: TreeId::ROOT,
        data: None,
    });
    let count_caps = |state: &State| {
        let width = state.size[0] as usize;
        let edge = design::DARK.border_strong.to_array();
        state
            .pixels
            .chunks_exact(width * 4)
            .rev()
            .take(85)
            .flat_map(|row| row[width * 2..].as_chunks::<4>().0)
            .filter(|pixel| **pixel == edge)
            .count()
    };
    assert_eq!(count_caps(&open), 0);
    gallery.frame(model, [focus], |_, _| {});
    let pad = |key| {
        [true, false].map(|pressed| UiEvent::PadKey {
            key,
            pressed,
            modifiers: Modifiers::NONE,
        })
    };
    gallery.frame(model, pad(Key::ArrowDown), |_, _| {});
    let collection = gallery.settled(model);
    assert_eq!(
        collection.tree.focus,
        collection.node(Role::Button, "Comet Courier").0
    );
    assert!(count_caps(&collection) > 0);

    gallery.frame(model, pad(Key::ArrowLeft), |_, _| {});
    let systems = gallery.settled(model);
    assert_eq!(
        systems.tree.focus,
        systems.node(Role::Button, "All Games, 11 games").0
    );
    assert!(count_caps(&systems) > 0);
    assert_ne!(count_caps(&collection), count_caps(&systems));

    gallery.frame(model, [UiEvent::PointerMoved([500., 200.])], |_, _| {});
    assert_eq!(count_caps(&gallery.settled(model)), 0);
}

#[test]
fn library_modes_render_in_the_real_shell() {
    use top_ui::{Key, Modifiers, game_list::ViewMode};

    let mut gallery = gallery();
    let mut games = library();
    games[0].sha1 = Some([1; 20]);
    games[1].sha1 = Some([2; 20]);
    gallery.shell.library.set_games(games);
    gallery.shell.library.set_database(
        [
            ([1; 20], database_game(top_ui::game_list::Compat::Perfect)),
            ([2; 20], database_game(top_ui::game_list::Compat::Playable)),
        ]
        .into(),
    );

    let model = ShellModel::default();
    let table = gallery.settled(model);
    table.node(Role::RadioButton, "Table view");
    table.node(Role::RadioButton, "Grid view");
    table.dump("views-table");

    let switch = |key| {
        [true, false].map(|pressed| UiEvent::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        })
    };
    gallery.frame(model, switch(Key::Num3), |_, _| {});
    assert_eq!(gallery.shell.library.view.mode, ViewMode::List);
    let list = gallery.settled(model);
    let row = list
        .node(Role::Button, "Alpine Rally '94")
        .1
        .bounds()
        .unwrap();
    assert!((row.height() - 48.).abs() < 0.1);
    list.node(Role::Button, "Sort: Title ↑");
    list.dump("views-list");

    let narrow = [600, 960];
    gallery.window = Some(narrow);
    gallery
        .backend
        .configure_surface(&SurfaceConfig { size: narrow })
        .unwrap();
    let list = gallery.settled(model);
    list.node(Role::Button, "Open systems sidebar");
    list.node(Role::Button, "Alpine Rally '94");
    list.dump("views-list-narrow");
}

fn database_game(state: top_ui::game_list::Compat) -> top_ui::game_list::DatabaseGame {
    top_ui::game_list::DatabaseGame {
        compatibility: Some(top_ui::game_list::Compatibility {
            state,
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn library_grid_renders_aligned_tile_metadata_in_the_real_shell() {
    use top_ui::game_list::{Compat, TileSize, ViewMode};

    let mut gallery = gallery();
    let mut games = library();
    let short = "Alpine Rally '94";
    let long = "Comet Courier: Deliveries Beyond the Ring and Through the Nebula";
    let untested = "Deep Harbor";
    for game in &mut games {
        // Without play history the Continue playing shelf stays away and
        // the first row of cards is whole in the window (the shelf has its
        // own gallery, `cards_gallery.rs`).
        game.last_played = None;
        match game.title.as_str() {
            "Alpine Rally '94" => game.sha1 = Some([1; 20]),
            "Comet Courier" => {
                game.title = long.into();
                game.sha1 = Some([2; 20]);
            }
            "Deep Harbor" => game.sha1 = Some([3; 20]),
            _ => {}
        }
    }
    gallery.shell.library.set_games(games);
    gallery.shell.library.set_database(
        [
            ([1; 20], database_game(Compat::Perfect)),
            ([2; 20], database_game(Compat::Perfect)),
        ]
        .into(),
    );
    gallery.shell.library.view.mode = ViewMode::Grid;
    let model = ShellModel::default();
    let grid = gallery.settled(model);

    // The compatibility pip sits in the cover's top-right corner and the
    // system chip at the card's foot, at the same place on every card.
    let meter = Compat::Perfect.color().to_array();
    let chip = design::DARK.tone(design::Tone::Neutral).1.to_array();
    let band = |title, color, pip| grid_tile_band(&grid, title, color, pip);
    for (color, pip) in [(meter, true), (chip, false)] {
        let short_band = band(short, color, pip);
        let long_band = band(long, color, pip);
        assert!(!short_band.is_empty());
        if pip {
            // A focused or hovered cover may be part way through its lift:
            // the pip rises with it, at the same size.
            assert!(short_band.len().abs_diff(long_band.len()) <= 1);
        } else {
            assert_eq!(short_band, long_band);
        }
    }
    let blank = band(untested, meter, true);
    assert!(blank.is_empty());
    assert!(band(untested, design::DARK.muted.to_array(), true).is_empty());
    let right_tile = grid.node(Role::Button, untested).1.bounds().unwrap();
    let refresh = grid
        .node(Role::Button, "Refresh library and clear the search")
        .1
        .bounds()
        .unwrap();
    // Tiles keep their size; spare width widens the gaps and then centres
    // the row, so at most a small margin is left beside the last column.
    let spare = refresh.x1 - right_tile.x1;
    assert!(
        (-2. ..(right_tile.x1 - right_tile.x0) / 4.).contains(&spare),
        "grid left spare width on the right: tile x1={} vs refresh x1={}",
        right_tile.x1,
        refresh.x1,
    );
    grid.dump("grid-medium");

    gallery.shell.library.view.tile = TileSize::Small;
    gallery.settled(model).dump("grid-small");

    let narrow = [600, 960];
    gallery.window = Some(narrow);
    gallery
        .backend
        .configure_surface(&SurfaceConfig { size: narrow })
        .unwrap();
    gallery.shell.library.view.tile = TileSize::Large;
    let narrow = gallery.settled(model);
    let first = narrow.node(Role::Button, short).1.bounds().unwrap();
    let second = narrow.node(Role::Button, long).1.bounds().unwrap();
    assert!((first.x0 - second.x0).abs() < 0.1);
    assert!(first.y1 < second.y0);
    narrow.dump("grid-narrow");
}

/// Find the pixel rows of a token in a card's compatibility pip lane (the
/// cover's top-right corner) or its chip lane (the card's foot).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn grid_tile_band(state: &State, game: &str, color: [u8; 4], pip: bool) -> Vec<usize> {
    let row = state.node(Role::Button, game).1.bounds().unwrap();
    let scale = f64::from(SCALE);
    let point = |n: f64| (n * scale).round() as usize;
    let (left, right, top, bottom) = if pip {
        (row.x1 - 45., row.x1 - 4., row.y0, row.y0 + 40.)
    } else {
        (row.x0 + 8., row.x0 + 76., row.y1 - 30., row.y1 - 4.)
    };
    let width = state.size[0] as usize;
    (point(top)..point(bottom))
        .filter(|&y| {
            let i = (y * width + point(left)) * 4;
            let j = (y * width + point(right)) * 4;
            state.pixels[i..j].as_chunks::<4>().0.contains(&color)
        })
        .collect()
}

#[test]
fn library_database_badges_draw_in_all_three_views() {
    use top_ui::game_list::{Compat, ViewMode};

    let mut gallery = gallery();
    gallery.shell.library.view.details_open = false;
    let size = [1920, 960];
    gallery.window = Some(size);
    gallery
        .backend
        .configure_surface(&SurfaceConfig { size })
        .unwrap();
    let mut games = library();
    // No Continue playing shelf: the first row of cards stays whole in the
    // window for the pixel band below.
    for game in &mut games {
        game.last_played = None;
    }
    let tested = games[0].title.clone();
    let untested = games[2].title.clone();
    games[0].sha1 = Some([1; 20]);
    games[2].sha1 = Some([2; 20]);
    games[4].sha1 = Some([3; 20]);
    games[6].sha1 = Some([4; 20]);
    gallery.shell.library.set_games(games);
    gallery.shell.library.set_database(
        [
            ([1; 20], database_game(Compat::Perfect)),
            ([3; 20], database_game(Compat::Playable)),
            ([4; 20], database_game(Compat::Loads)),
        ]
        .into(),
    );
    let model = ShellModel::default();
    for mode in [ViewMode::Table, ViewMode::List, ViewMode::Grid] {
        gallery.shell.library.view.mode = mode;
        let drawn = gallery.settled(model);
        for (title, state) in [(&tested, "Perfect"), (&untested, "Untested")] {
            assert!(
                drawn
                    .node(Role::Button, title)
                    .1
                    .description()
                    .unwrap()
                    .contains(&format!("Compatibility: {state}."))
            );
        }
        let row = drawn.node(Role::Button, &tested).1.bounds().unwrap();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let y = |point: f64| (point * f64::from(SCALE)) as usize;
        let stride = 4 * size[0] as usize;
        let band = &drawn.pixels[y(row.y0) * stride..y(row.y1) * stride];
        assert!(
            band.as_chunks::<4>()
                .0
                .contains(&Compat::Perfect.color().to_array()),
            "{mode:?}"
        );
        drawn.dump(&format!("library-database-{}", mode.key()));
    }
    let grid = gallery.settled(model);
    gallery.frame(model, [grid.click(Role::Button, "Filters")], |_, _| {});
    let menu = gallery.frame(model, [], |_, _| {});
    gallery.frame(model, [menu.click(Role::CheckBox, "Perfect")], |_, _| {});
    gallery.frame(model, press(Key::Escape), |_, _| {});
    let active = gallery.settled(model);
    active.node(Role::Button, "Remove Perfect filter");
    active.dump("library-database-grid-filters");
}

#[test]
fn library_game_sidebar_renders_dock_rail_and_sheet() {
    use top_ui::game_list::{CartridgeHashes, Compat, SidebarData, SidebarFacts, ViewMode};

    let mut gallery = gallery();
    let mut games = library();
    let game = &mut games[0];
    game.sha1 = Some([9; 20]);
    game.details.year = Some(1994);
    game.details.publisher = Some("Northstar".into());
    game.details.code = Some("MK-001".into());
    game.details.header_name = Some("ALPINE RALLY 94".into());
    game.details.file = Some("/Games/Mega Drive/Alpine Rally '94.md".into());
    let id = game.id;
    let title = game.title.clone();
    gallery.shell.library.set_games(games);
    gallery.shell.library.set_cartridge_hashes(
        id,
        CartridgeHashes {
            crc32: 0x1234_abcd,
            md5: [8; 16],
            sha1: [9; 20],
        },
        true,
    );
    gallery.shell.library.set_sidebar_facts(
        (id, SidebarData::Board),
        std::sync::Arc::new(SidebarFacts {
            board: Some("SRAM · From the cartridge header".into()),
            ..SidebarFacts::default()
        }),
    );
    let mut record = database_game(Compat::Playable);
    let compat = record.compatibility.as_mut().unwrap();
    compat.note = Some("A brief crackle during the opening logo.".into());
    compat.issues = Some(vec!["Audio".into()]);
    compat.tested_by = vec!["human".into()];
    compat.human_build = Some("9439b1600".into());
    compat.updated_at = Some("2026-12-07".into());
    compat.issue_url = Some("https://github.com/Tower-of-Power/games/issues/1".into());
    gallery
        .shell
        .library
        .set_database([([9; 20], record)].into());
    gallery.shell.library.view.mode = ViewMode::Grid;
    let size = [2100, 1440];
    gallery.window = Some(size);
    let model = ShellModel::default();
    let initial = gallery.frame(model, [], |_, _| {});
    let mut focus = initial.click(Role::Button, &title);
    if let UiEvent::Accessibility(request) = &mut focus {
        request.action = Action::Focus;
    }
    gallery.frame(model, [focus], |_, _| {});
    gallery.frame(
        model,
        [true, false].map(|pressed| UiEvent::PadKey {
            key: Key::Tab,
            pressed,
            modifiers: Modifiers::NONE,
        }),
        |_, _| {},
    );
    let dock = gallery.settled(model);
    assert_eq!(dock.tree.focus, dock.node(Role::Button, "Play").0);
    dock.node(Role::Button, "Report a problem");
    dock.dump("game-sidebar-dock");

    gallery.frame(
        model,
        [dock.click(Role::Button, "Fold game details")],
        |_, _| {},
    );
    let rail = gallery.settled(model);
    rail.node(Role::Button, "Open game details");
    assert!(rail.find(Role::Button, "Play").is_none());
    rail.dump("game-sidebar-rail");

    let size = [1020, 1200];
    gallery.window = Some(size);
    gallery
        .backend
        .configure_surface(&SurfaceConfig { size })
        .unwrap();
    let narrow = gallery.frame(model, [], |_, _| {});
    gallery.frame(
        model,
        [narrow.click(Role::Button, "Open game details")],
        |_, _| {},
    );
    let sheet = gallery.settled(model);
    assert_eq!(sheet.tree.focus, sheet.node(Role::Button, "Play").0);
    sheet.node(Role::Button, "Back");
    sheet.dump("game-sidebar-sheet");
    assert!(!gallery.shell.library.view.details_open);
}

#[test]
fn library_hosted_pictures_render_in_the_collection_sidebar_and_viewer() {
    use std::sync::Arc;
    use top_ui::game_list::{GameMedia, MediaFile, MediaSlot, ViewMode};

    let mut gallery = gallery();
    let mut games = library();
    let title = games[0].title.clone();
    games[0].sha1 = Some([9; 20]);
    gallery.shell.library.set_games(games);
    let mut record = database_game(top_ui::game_list::Compat::Playable);
    let media = |name| MediaFile {
        url: format!("https://example.invalid/{name}.png"),
        sha256: None,
    };
    record.media.push(GameMedia {
        front: Some(media("cover")),
        title: Some(media("title")),
        screenshots: vec![media("shot")],
        ..GameMedia::default()
    });
    let shell = &mut gallery.shell;
    shell.library.set_database([([9; 20], record)].into());
    shell.library.view.mode = ViewMode::Grid;
    gallery.window = Some([1980, 1440]);
    let model = ShellModel::default();
    let initial = gallery.frame(model, [], |_, _| {});
    let mut focus = initial.click(Role::Button, &title);
    if let UiEvent::Accessibility(request) = &mut focus {
        request.action = Action::Focus;
    }
    gallery.frame(model, [focus], |_, _| {});
    let requests = gallery.shell.library.media_plan().requests.clone();
    assert!(requests.iter().any(|request| request.key.height != 0));
    assert!(
        requests
            .iter()
            .any(|request| request.key.slot == MediaSlot::Title)
    );
    for request in requests {
        let image = hosted_picture(request.key.slot);
        assert!(
            gallery
                .shell
                .library
                .receive_picture(request.key, std::sync::Arc::new(image))
        );
    }
    gallery.frame(model, [], |_, _| {});
    gallery.tick += 12;
    let dock = gallery.settled(model);
    dock.node(Role::Button, "Title screen");
    dock.dump("library-hosted-pictures");
    gallery.frame(model, [dock.click(Role::Button, "Title screen")], |_, _| {});
    render_hosted_viewer(&mut gallery, model);
    gallery.frame(model, press(Key::Escape), |_, _| {});
    gallery.shell.library.view.mode = ViewMode::List;
    gallery.frame(model, [], |_, _| {});
    let list_key = gallery
        .shell
        .library
        .media_plan()
        .requests
        .iter()
        .find(|request| request.key.height == 60)
        .unwrap()
        .key
        .clone();
    gallery.shell.library.receive_picture(
        list_key,
        Arc::new(egui::ColorImage::filled(
            [42, 60],
            egui::Color32::from_rgb(41, 161, 130),
        )),
    );
    gallery.frame(model, [], |_, _| {});
    gallery.tick += 12;
    gallery.settled(model).dump("library-hosted-list");
}

const CORNERS: [[u8; 3]; 4] = [
    [213, 71, 79],
    [58, 184, 129],
    [60, 109, 213],
    [237, 191, 55],
];

#[allow(clippy::large_types_passed_by_value)] // The gallery mirrors the shell’s by-value model.
fn render_hosted_viewer(gallery: &mut Gallery, model: ShellModel<'_>) {
    use top_ui::game_list::MediaSlot;
    let loading = gallery.frame(model, [], |_, _| {});
    loading.node(Role::Label, "Loading…");
    let native = gallery
        .shell
        .library
        .media_plan()
        .requests
        .iter()
        .find(|request| request.key.height == 0)
        .unwrap()
        .clone();
    assert_eq!(native.key.slot, MediaSlot::Title);
    gallery
        .shell
        .library
        .picture_unavailable(&native.key, native.need.unwrap());
    gallery
        .frame(model, [], |_, _| {})
        .node(Role::Label, "Picture unavailable");
    let mut image = egui::ColorImage::filled([160, 112], egui::Color32::BLACK);
    for (index, pixel) in image.pixels.iter_mut().enumerate() {
        let quadrant = usize::from(index % 160 >= 80) + 2 * usize::from(index / 160 >= 56);
        let [red, green, blue] = CORNERS[quadrant];
        *pixel = egui::Color32::from_rgb(red, green, blue);
    }
    gallery
        .shell
        .library
        .receive_picture(native.key, std::sync::Arc::new(image));
    gallery.frame(model, [], |_, _| {});
    gallery.tick += 12;
    let viewer = gallery.settled(model);
    viewer.node(Role::Button, "Close picture");
    assert_viewer_corners(&viewer);
    viewer.dump("library-hosted-picture-viewer");
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn assert_viewer_corners(viewer: &State) {
    let bounds = viewer.node(Role::Image, "Title screen").1.bounds().unwrap();
    let width = bounds.x1 - bounds.x0;
    let height = bounds.y1 - bounds.y0;
    let scale = f64::from(SCALE);
    let factor = width * scale / 160.;
    assert!((factor.round() - factor).abs() < 0.02);
    assert!((height * scale / 112. - factor).abs() < 0.02);
    assert!(bounds.x0 >= 0. && bounds.x1 * scale <= f64::from(viewer.size[0]));
    assert!(bounds.y0 >= 0. && bounds.y1 * scale <= f64::from(viewer.size[1]));
    for (quadrant, (x, y)) in [
        (1. / 160., 1. / 112.),
        (159. / 160., 1. / 112.),
        (1. / 160., 111. / 112.),
        (159. / 160., 111. / 112.),
    ]
    .into_iter()
    .enumerate()
    {
        let x = ((bounds.x0 + x * width) * scale) as usize;
        let y = ((bounds.y0 + y * height) * scale) as usize;
        let pixel = 4 * (y * viewer.size[0] as usize + x);
        assert_eq!(
            &viewer.pixels[pixel..pixel + 3],
            &CORNERS[quadrant],
            "corner {quadrant}"
        );
    }
}

fn hosted_picture(slot: top_ui::game_list::MediaSlot) -> egui::ColorImage {
    use top_ui::game_list::MediaSlot;
    let (size, colour) = match slot {
        MediaSlot::Front | MediaSlot::BoxBack => ([66, 94], egui::Color32::from_rgb(41, 161, 130)),
        MediaSlot::Title => ([160, 112], egui::Color32::from_rgb(181, 85, 104)),
        MediaSlot::Screenshot(_) => ([160, 112], egui::Color32::from_rgb(70, 125, 196)),
    };
    let mut image = egui::ColorImage::filled(size, colour);
    for (index, pixel) in image.pixels.iter_mut().enumerate() {
        if (index / size[0] / 8 + index % size[0] / 8).is_multiple_of(2) {
            *pixel = colour.gamma_multiply(0.65);
        }
    }
    image
}

#[test]
#[allow(clippy::too_many_lines)] // Multi-frame gallery fixture for Mega LD tray.
fn mega_ld_library_and_open_tray_gallery() {
    use top_ui::{
        game_list::System,
        shell::{DiscKind, DiscReading},
    };
    let mut gallery = gallery();
    gallery.window = Some([1920, 1080]);
    let mut games = library();
    games.push(Game {
        id: GameId(100),
        title: "Synthetic Mega LD".into(),
        details: CartridgeDetails {
            code: Some("TOP-LD-01".into()),
            header_name: Some("Synthetic Mega LD".into()),
            file: Some("Synthetic Mega LD.mmi".into()),
            ..Default::default()
        },
        sha1: None,
        system: Some("Mega LD".into()),
        catalogue_system: System::MegaLd,
        region: Some("USA".into()),
        size_bytes: Some(12 * 1024 * 1024),
        date_added: None,
        favourite: false,
        last_played: None,
    });
    gallery.shell.library.set_games(games);
    gallery.shell.library.view.system = System::MegaLd;
    let list = gallery.settled(ShellModel::default());
    list.node(Role::Button, "Sega - Mega LD (LaserActive), 1 game");
    list.node(Role::Button, "Synthetic Mega LD");
    list.dump("mega-ld-library");

    let disc = DiscReading {
        kind: DiscKind::MegaLd,
        video_fault: false,
        tray: Some((true, 2, 0)),
        titles: vec!["Side A".into(), "Side B".into()],
        short: "Mega LD".into(),
        detail: "Mega LD · LaserActive".into(),
    };
    let mut model = running(&EMPTY);
    model.status.cd = Some(&disc);
    let board = BoardReading {
        short: "Mega LD",
        full: "Mega LD · LaserActive · Sega PAC",
        source: BoardSource::Explicit,
        console: None,
        tape: None,
        pocket: false,
        neogeo: None,
    };
    model.status.board = Some(&board);
    let bar = gallery.settled(model);
    bar.node(Role::Label, "Tray open");
    gallery.frame(model, [bar.click(Role::Button, "Game")], |_, _| {});
    for _ in 0..10 {
        gallery.frame(model, [], |_, _| {});
    }
    let game = gallery.frame(model, [], |_, _| {});
    assert!(
        game.tree
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Start console without a game"))
    );
    // The tray and the sides are in Game → Disc (UX-A2).
    let disc_menu = game
        .tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Disc"))
        .unwrap()
        .0;
    gallery.frame(
        model,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: disc_menu,
            target_tree: TreeId::ROOT,
            data: None,
        })],
        |_, _| {},
    );
    for _ in 0..10 {
        gallery.frame(model, [], |_, _| {});
    }
    let menu = gallery.see().frame(model, [], |_, _| {});
    menu.node(Role::MenuItem, "Close tray");
    menu.node(Role::MenuItem, "No disc");
    let flip = menu
        .tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Flip side"))
        .unwrap()
        .0;
    gallery.frame(
        model,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: flip,
            target_tree: TreeId::ROOT,
            data: None,
        })],
        |_, _| {},
    );
    for _ in 0..10 {
        gallery.frame(model, [], |_, _| {});
    }
    let sides = gallery.see().frame(model, [], |_, _| {});
    assert!(sides.node(Role::MenuItem, "Side A ✓").1.is_disabled());
    sides.dump("mega-ld-tray");
    let chosen = gallery.frame(model, [sides.click(Role::MenuItem, "Side B")], |_, _| {});
    assert!(
        chosen
            .output
            .commands
            .contains(&top_ui::shell::ShellCommand::CdDisc(1))
    );
}

#[test]
fn music_gallery() {
    use std::{path::Path, time::Instant};
    use top_music::{Effect, Id, Note, Row, compiler, format};
    use top_ui::music::Music;

    let dir = tempfile::tempdir().unwrap();
    let now = Instant::now();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../top-music/tests/fixtures/groove.topsong");
    let conflict = dir.path().join("conflict.topsong");
    let mut song = format::load_song(&fixture).unwrap();
    let psg = Row {
        note: Note::Pitch(60),
        instrument: Some(Id(2)),
        ..Row::default()
    };
    song.subsongs[0].patterns[8].insert(Id(0), vec![psg.clone()]);
    song.subsongs[0].patterns[9].get_mut(&Id(0)).unwrap()[0] = Row {
        effects: vec![Some(Effect {
            command: 0x20,
            value: 0x31,
        })],
        ..psg
    };
    let diagnostic = compiler::compile(&song, 0, compiler::Options::default()).unwrap_err();
    format::save_song(&conflict, &song).unwrap();

    for (name, fixture) in [
        ("music-empty", None),
        ("music-groove", Some(&fixture)),
        ("music-conflict", Some(&conflict)),
    ] {
        let mut gallery = Gallery {
            scale: Some(1.),
            ..Gallery::default()
        };
        let mut music = Music::new(dir.path().join("backup"));
        if let Some(path) = fixture {
            music.open(path.clone(), now);
        }
        if name == "music-conflict" {
            music.set_diagnostic(Some(&diagnostic));
        }
        let mut draw = |ui: &mut egui::Ui| {
            music.show(ui, now, 0, false);
        };
        gallery.page([], &mut draw);
        let state = gallery.see().page([], &mut draw);
        let cell = if name == "music-empty" {
            "FM1 row 0x00 note ..., instrument .., volume .., effects ...."
        } else {
            "FM1 row 0x00 note C-4, instrument 01, volume 7F, effects 0900"
        };
        let noise = if name == "music-conflict" {
            "Noise row 0x00 note C-5, instrument 02, volume .., effects 2031"
        } else {
            "Noise row 0x00 note ..., instrument .., volume .., effects ...."
        };
        state.node(Role::GridCell, cell);
        let last = state.node(Role::GridCell, noise).1.bounds().unwrap();
        let inspector = state
            .node(Role::Button, "Hide Inspector")
            .1
            .bounds()
            .unwrap();
        assert!(
            last.x1 <= inspector.x0,
            "last channel at {last:?}, inspector at {inspector:?}"
        );
        state.dump(name);
        let samples = state.node(Role::Button, "Samples").1.bounds().unwrap();
        let import = state.node(Role::Button, "Import WAV…").1.bounds().unwrap();
        assert!(import.y0 >= samples.y1);
        if name == "music-conflict" {
            let offender = state
                .node(
                    Role::GridCell,
                    "PSG3 row 0x00 note C-5, instrument 02, volume .., effects ....",
                )
                .1
                .bounds()
                .unwrap();
            assert!(has_warning_pixel(&state, offender));
        }
        if name == "music-groove" {
            music_inspector_gallery(&mut gallery, &state, &mut draw);
        }
    }
}

#[test]
fn music_neogeo_gallery() {
    use std::{path::Path, time::Instant};
    use top_ui::music::Music;

    let dir = tempfile::tempdir().unwrap();
    let now = Instant::now();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../top-music/tests/fixtures/neogeo.topsong");
    let mut gallery = Gallery {
        scale: Some(1.),
        ..Gallery::default()
    };
    let mut music = Music::new(dir.path().join("backup"));
    music.open(fixture, now);
    let mut draw = |ui: &mut egui::Ui| {
        music.show(ui, now, 0, false);
    };
    gallery.page([], &mut draw);
    let state = gallery.see().page([], &mut draw);
    state.node(
        Role::GridCell,
        "FM1 row 0x00 note C-4, instrument 00, volume 64, effects 2103",
    );
    state.node(Role::Button, "    02  ADPCM-A");
    state.node(Role::Button, "    03  ADPCM-B");
    let samples = state.node(Role::Button, "Samples").1.bounds().unwrap();
    let import = state.node(Role::Button, "Import WAV…").1.bounds().unwrap();
    assert!(import.y0 >= samples.y1);
    state.dump("music-neogeo");

    // Select the ADPCM-B instrument in the tree to exercise its inspector panel.
    gallery.page([state.click(Role::Button, "    03  ADPCM-B")], &mut draw);
    let inspected = gallery.see().page([], &mut draw);
    inspected.node(Role::Button, "Hide Inspector");
    assert_eq!(
        inspected
            .node(Role::SpinButton, "Sample rate")
            .1
            .numeric_value(),
        Some(6944.)
    );
    inspected.dump("music-neogeo-adpcm-b-inspector");
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn has_warning_pixel(state: &State, bounds: top_ui::accesskit::Rect) -> bool {
    let width = usize::try_from(state.size[0]).unwrap();
    (bounds.y0.ceil() as usize..bounds.y1.floor() as usize).any(|y| {
        (bounds.x0.ceil() as usize..bounds.x1.floor() as usize).any(|x| {
            let start = (y * width + x) * 4;
            state.pixels[start..start + 4] == DARK.warning_subtle.to_array()
        })
    })
}

fn music_inspector_gallery(
    gallery: &mut Gallery,
    tracker: &State,
    draw: &mut impl FnMut(&mut egui::Ui),
) {
    gallery.page([tracker.click(Role::Button, "Piano roll")], &mut *draw);
    let roll = gallery.page([], &mut *draw);
    gallery.page([roll.click(Role::Button, "Song")], &mut *draw);
    let roll = gallery.see().page([], &mut *draw);
    roll.node(Role::Button, "FM1 C-4 row 0x00 length 2");
    roll.node(Role::Button, "FM1 row 0x00 velocity 7F");
    roll.node(Role::Button, "FM1 row 0x02 velocity empty");
    roll.dump("music-piano-roll");
    gallery.page([roll.click(Role::Button, "Tracker")], &mut *draw);

    for _ in 0..3 {
        let current = gallery.page([], &mut *draw);
        gallery.page(
            [current.click(Role::Button, "FM1 effect columns +")],
            &mut *draw,
        );
    }
    let expanded = gallery.page([], &mut *draw);
    expanded.node(
        Role::GridCell,
        "FM1 row 0x01 note ..., instrument .., volume .., effects 0104 0423 0A02 ....",
    );
    for (name, value) in [("ALG", 4.), ("FB", 3.)] {
        let current = gallery.page([], &mut *draw);
        gallery.page(
            [UiEvent::Accessibility(ActionRequest {
                action: Action::SetValue,
                target_node: current.node(Role::SpinButton, name).0,
                target_tree: TreeId::ROOT,
                data: Some(top_ui::accesskit::ActionData::NumericValue(value)),
            })],
            &mut *draw,
        );
    }
    let fm = gallery.see().page([], &mut *draw);
    let alg = fm.node(Role::SpinButton, "ALG").1;
    assert_eq!(alg.numeric_value(), Some(4.));
    let name = fm
        .node(Role::TextInput, "Instrument name")
        .1
        .bounds()
        .unwrap();
    assert!(name.y1 <= alg.bounds().unwrap().y0);
    assert!(name.x1 - name.x0 > 200.);
    let routing = fm
        .node(Role::Image, "Algorithm 4, feedback 3")
        .1
        .bounds()
        .unwrap();
    assert!((119. ..=121.).contains(&(routing.y1 - routing.y0)));
    fm.dump("music-fm-inspector");

    gallery.page([fm.click(Role::Button, "    02  PSG")], &mut *draw);
    let psg = gallery.see().page([], &mut *draw);
    psg.node(Role::Button, "Audition · PSG1");
    let (_, bar) = psg.node(Role::Slider, "Volume step 1 of 3");
    let bounds = bar.bounds().unwrap();
    assert!((63. ..=65.).contains(&(bounds.y1 - bounds.y0)));
    psg.node(Role::Button, "Loop · 2");
    psg.node(Role::Button, "Release · none");
    assert!(psg.find(Role::SpinButton, "Volume value").is_none());
    psg.dump("music-psg-inspector");
}

#[test]
fn music_hardware_preview_transport() {
    use sha2::{Digest, Sha256};

    let dir = tempfile::tempdir().unwrap();
    let now = std::time::Instant::now();
    let mut music = top_ui::music::Music::new(dir.path().join("backup"));
    let mut gallery = Gallery {
        scale: Some(1.),
        ..Gallery::default()
    };
    let mut draw = |ui: &mut egui::Ui| {
        music.show(ui, now, 0, false);
    };
    gallery.page([], &mut draw);
    let initial = gallery.page([], &mut draw);
    let role = Role::CheckBox;
    let label = "Hardware preview";
    assert_eq!(initial.node(role, label).1.toggled(), Some(Toggled::False));
    gallery.page([initial.click(role, label)], &mut draw);
    for _ in 0..15 {
        gallery.page([], &mut draw);
    }
    let enabled = gallery.see().page([], &mut draw);
    assert_eq!(enabled.node(role, label).1.toggled(), Some(Toggled::True));
    enabled.dump("music-hardware-preview");
    if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        assert_eq!(
            format!("{:x}", Sha256::digest(&enabled.pixels)),
            "c385bc53ed9ff3380716b949deaf02df7c51747a82464db606208cf438ba5c40"
        );
    }
    assert!(music.hardware_preview());
    assert!(
        music
            .take_actions()
            .contains(&top_ui::music::Action::HardwarePreview)
    );
}

#[test]
fn music_macro_keyboard() {
    let dir = tempfile::tempdir().unwrap();
    let now = std::time::Instant::now();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../top-music/tests/fixtures/groove.topsong");
    let mut music = top_ui::music::Music::new(dir.path().join("backup"));
    music.open(fixture, now);
    let mut gallery = Gallery {
        scale: Some(1.),
        ..Gallery::default()
    };
    let mut draw = |ui: &mut egui::Ui| {
        music.show(ui, now, 0, false);
    };
    gallery.page([], &mut draw);
    let fm = gallery.page([], &mut draw);
    gallery.page([fm.click(Role::Button, "    02  PSG")], &mut draw);
    let psg = gallery.page([], &mut draw);
    let volume = psg.node(Role::Slider, "Volume step 1 of 3").0;
    gallery.page(
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_node: volume,
            target_tree: TreeId::ROOT,
            data: None,
        })],
        &mut draw,
    );
    let key = |key| {
        [true, false].map(|pressed| UiEvent::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
    };
    gallery.page(key(Key::ArrowUp), &mut draw);
    let edited = gallery.page([], &mut draw);
    assert_eq!(
        edited
            .node(Role::Slider, "Volume step 1 of 3")
            .1
            .numeric_value(),
        Some(13.)
    );
    let opening = gallery.page(key(Key::Enter), &mut draw);
    let (entry, _) = opening.node(Role::TextInput, "Volume value for step 1");
    assert_eq!(opening.tree.focus, entry);
    let typed = gallery.page([UiEvent::Text("5".into())], &mut draw);
    assert!(
        typed
            .tree
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::TextRun && node.value() == Some("5"))
    );
    gallery.page(key(Key::Enter), &mut draw);
    let edited = gallery.page([], draw);
    assert_eq!(
        edited
            .node(Role::Slider, "Volume step 1 of 3")
            .1
            .numeric_value(),
        Some(5.)
    );
}

const ATARI_BOARD: BoardReading<'_> = BoardReading {
    short: "F8",
    full: "F8 — 8 KiB, two banks. Identified by the cartridge catalogue.",
    source: BoardSource::Catalogue,
    console: Some(ConsoleReading::new(false, false, true, true, [true, false])),
    tape: None,
    pocket: false,
    neogeo: None,
};

/// A SECAM console: the TV type switch is not wired to anything.
const SECAM_BOARD: BoardReading<'_> = BoardReading {
    short: "4K",
    full: "4K — 4 KiB, no banking. Identified by the cartridge catalogue.",
    source: BoardSource::Catalogue,
    console: Some(ConsoleReading::new(false, false, true, false, [true, true])),
    tape: None,
    pocket: false,
    neogeo: None,
};

fn atari<'a>(
    slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT],
    board: &'a BoardReading<'a>,
) -> ShellModel<'a> {
    let mut model = running(slots);
    model.status.board = Some(board);
    model
}

#[test]
fn atari_2600_console_bar_shows_every_switch_as_the_machine_reads_it() {
    let mut gallery = gallery();
    let state = gallery.settled(atari(&EMPTY, &ATARI_BOARD));
    state.node(Role::Toolbar, "Console switches");
    for name in [
        "Power",
        "Game Reset",
        "Select",
        "TV type Color",
        "TV type B&W",
        "Left difficulty A",
        "Left difficulty B",
        "Right difficulty A",
        "Right difficulty B",
    ] {
        assert!(
            !state.node(Role::Button, name).1.is_disabled(),
            "{name} should be available"
        );
    }
    // The machine reads Color, left A and right B; the bar says the same.
    for (name, on) in [
        ("TV type Color", true),
        ("TV type B&W", false),
        ("Left difficulty A", true),
        ("Left difficulty B", false),
        ("Right difficulty A", false),
        ("Right difficulty B", true),
    ] {
        let toggled = state.node(Role::Button, name).1.toggled();
        assert_eq!(toggled == Some(Toggled::True), on, "{name}");
    }
    // The toolbar's reset is the power switch on this console.
    state.node(Role::Button, "Power");
    state.dump("atari-console-bar");
}

#[test]
fn atari_2600_bar_buttons_send_console_commands() {
    let mut gallery = gallery();
    let model = atari(&EMPTY, &ATARI_BOARD);
    let state = gallery.settled(model);
    for (name, switch) in [
        ("Game Reset", ConsoleSwitch::GameReset),
        ("Select", ConsoleSwitch::Select),
        ("TV type B&W", ConsoleSwitch::Colour),
        ("Left difficulty B", ConsoleSwitch::LeftDifficulty),
        ("Right difficulty A", ConsoleSwitch::RightDifficulty),
    ] {
        let click = state.click(Role::Button, name);
        let pressed = gallery.frame(model, [click], |_, _| {});
        assert!(
            pressed
                .output
                .commands
                .contains(&ShellCommand::Console(switch)),
            "{name}"
        );
    }
    // Power is a reset, which waits until locked games are where they were.
    let mut waiting = model;
    for rejoining in [false, true] {
        waiting.status.rejoining = rejoining;
        let click = state.click(Role::Button, "Power");
        let pressed = gallery.frame(waiting, [click], |_, _| {});
        let sent = pressed.output.commands.contains(&ShellCommand::Reset);
        assert_eq!(sent, !rejoining);
    }
    // A switch already in that position sends nothing.
    let click = state.click(Role::Button, "TV type Color");
    let same = gallery.frame(model, [click], |_, _| {});
    assert!(
        !same
            .output
            .commands
            .iter()
            .any(|command| matches!(command, ShellCommand::Console(_)))
    );
}

const POCKET_BOARD: BoardReading<'_> = BoardReading {
    short: "NGPC",
    full: "Runs on the Neo Geo Pocket Color. Identified by the cartridge header.",
    source: BoardSource::Header,
    console: None,
    tape: None,
    pocket: true,
    neogeo: None,
};

/// Open the Game menu of a running game and return its settled frame.
#[allow(clippy::large_types_passed_by_value)] // The gallery mirrors the shell’s by-value model.
fn system_menu(
    gallery: &mut Gallery,
    model: ShellModel<'_>,
    name: &str,
    scene: &str,
) -> Vec<(NodeId, bool)> {
    let bar = gallery.settled(model);
    gallery.frame(model, [bar.click(Role::Button, "Game")], |_, _| {});
    for _ in 0..10 {
        gallery.frame(model, [], |_, _| {});
    }
    let menu = gallery.see().frame(model, [], |_, _| {});
    menu.dump(scene);
    menu.tree
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some(name))
        .map(|(id, node)| (*id, node.is_disabled()))
        .collect()
}

#[test]
fn the_pocket_power_switch_is_in_the_system_menu_of_a_pocket_game_only() {
    let mut gallery = gallery();
    let pocket = system_menu(
        &mut gallery,
        atari(&EMPTY, &POCKET_BOARD),
        "Neo Geo Pocket Power",
        "pocket-system-menu",
    );
    assert_eq!(pocket.len(), 1, "one Power item");
    assert!(!pocket[0].1, "it is available while the game runs");
    // Another game's menu does not offer it.
    let mut other_gallery = self::gallery();
    let other = system_menu(
        &mut other_gallery,
        atari(&EMPTY, &BOARD),
        "Neo Geo Pocket Power",
        "other-system-menu",
    );
    assert!(other.is_empty());
}

#[test]
fn the_pocket_power_menu_item_sends_the_power_command() {
    let mut gallery = gallery();
    let model = atari(&EMPTY, &POCKET_BOARD);
    let power = system_menu(
        &mut gallery,
        model,
        "Neo Geo Pocket Power",
        "pocket-power-click",
    )[0]
    .0;
    let chosen = gallery.frame(
        model,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: power,
            target_tree: TreeId::ROOT,
            data: None,
        })],
        |_, _| {},
    );
    assert!(
        chosen
            .output
            .commands
            .contains(&top_ui::shell::ShellCommand::PocketPower)
    );
}

#[test]
fn the_pocket_rows_are_distinct_library_systems() {
    use top_ui::game_list::System;
    let mono = System::NeoGeoPocket.info();
    let colour = System::NeoGeoPocketColor.info();
    // The chips are short enough not to clip; the sidebar keeps the full names.
    assert_eq!(mono.short, "Pocket");
    assert_eq!(colour.short, "Pocket Color");
    assert_eq!(colour.label, "SNK - Neo Geo Pocket Color");
    assert_ne!(mono.key, colour.key);
    assert_ne!(mono.mark, colour.mark);
    for system in [System::NeoGeoPocket, System::NeoGeoPocketColor] {
        assert_eq!(System::from_key(system.info().key), Some(system));
        assert!(System::ROWS.contains(&system));
    }
    let mut gallery = gallery();
    gallery.window = Some([1920, 1080]);
    let mut games = library();
    for (id, title, system) in [
        (200, "Synthetic Pocket", System::NeoGeoPocket),
        (201, "Synthetic Pocket Colour", System::NeoGeoPocketColor),
    ] {
        games.push(Game {
            id: GameId(id),
            title: title.into(),
            details: CartridgeDetails {
                header_name: Some(title.into()),
                file: Some(format!("{title}.ngc")),
                ..Default::default()
            },
            sha1: None,
            // What the desktop's list shows: the chip's short name.
            system: Some(system.info().short.into()),
            catalogue_system: system,
            region: None,
            size_bytes: Some(512 * 1024),
            date_added: None,
            favourite: false,
            last_played: None,
        });
    }
    gallery.shell.library.set_games(games);
    let list = gallery.settled(ShellModel::default());
    list.node(Role::Button, "SNK - Neo Geo Pocket, 1 game");
    list.node(Role::Button, "SNK - Neo Geo Pocket Color, 1 game");
    list.dump("pocket-library");
}

const fn deck(playing: bool, selected: u32, cues: u16) -> top_host_api::TapeStatus {
    top_host_api::TapeStatus {
        loads: 3,
        selected,
        playing,
        position: 44_100 * 75,
        length: 44_100 * 300,
        rate: 44_100,
        cues,
        requested_id: 2,
    }
}

const fn supercharger_board(tape: top_host_api::TapeStatus) -> BoardReading<'static> {
    BoardReading {
        short: "AR",
        full: "AR \u{2014} Supercharger. Identified by the cartridge catalogue.",
        source: BoardSource::Catalogue,
        console: Some(ConsoleReading::new(false, false, true, true, [true, false])),
        tape: Some(tape),
        pocket: false,
        neogeo: None,
    }
}

#[test]
fn supercharger_tape_deck_shows_the_transport_as_the_machine_reads_it() {
    let mut gallery = gallery();
    let board = supercharger_board(deck(false, 1, 1));
    let state = gallery.settled(atari(&EMPTY, &board));
    state.node(Role::Toolbar, "Tape deck");
    for name in [
        "Play tape",
        "Stop tape",
        "Rewind tape",
        "Load 1 of 3",
        "Load 2 of 3",
        "Load 3 of 3",
    ] {
        assert!(
            !state.node(Role::Button, name).1.is_disabled(),
            "{name} should be available"
        );
    }
    // The tape is cued to the second load.
    for (name, on) in [
        ("Load 1 of 3", false),
        ("Load 2 of 3", true),
        ("Load 3 of 3", false),
    ] {
        let toggled = state.node(Role::Button, name).1.toggled();
        assert_eq!(toggled == Some(Toggled::True), on, "{name}");
    }
    state.dump("atari-tape-deck");

    // While the tape plays the deck says nothing about waiting.
    let playing = supercharger_board(deck(true, 0, 1));
    let state = gallery.settled(atari(&EMPTY, &playing));
    state.dump("atari-tape-deck-playing");
}

#[test]
fn supercharger_deck_buttons_send_tape_keys() {
    let mut gallery = gallery();
    let board = supercharger_board(deck(false, 0, 0));
    let model = atari(&EMPTY, &board);
    let state = gallery.settled(model);
    for (name, key) in [
        ("Play tape", TapeKey::Play),
        ("Stop tape", TapeKey::Stop),
        ("Rewind tape", TapeKey::Rewind),
        ("Load 3 of 3", TapeKey::Cue(2)),
    ] {
        let click = state.click(Role::Button, name);
        let pressed = gallery.frame(model, [click], |_, _| {});
        assert!(
            pressed.output.commands.contains(&ShellCommand::Tape(key)),
            "{name}"
        );
    }
    // The load the tape is already cued to sends nothing.
    let click = state.click(Role::Button, "Load 1 of 3");
    let same = gallery.frame(model, [click], |_, _| {});
    assert!(
        !same
            .output
            .commands
            .iter()
            .any(|command| matches!(command, ShellCommand::Tape(_)))
    );
}

#[test]
fn a_cartridge_without_a_deck_has_no_tape_bar() {
    let mut gallery = gallery();
    let state = gallery.settled(atari(&EMPTY, &ATARI_BOARD));
    assert!(state.find(Role::Toolbar, "Tape deck").is_none());
}

#[test]
fn atari_2600_hotkeys_work_only_while_a_console_runs() {
    let mut gallery = gallery();
    let model = atari(&EMPTY, &ATARI_BOARD);
    gallery.settled(model);
    for (key, modifiers, switch) in [
        (Key::F7, Modifiers::NONE, ConsoleSwitch::GameReset),
        (Key::F8, Modifiers::NONE, ConsoleSwitch::Select),
        (Key::F9, Modifiers::NONE, ConsoleSwitch::Colour),
        (Key::F7, Modifiers::SHIFT, ConsoleSwitch::LeftDifficulty),
        (Key::F8, Modifiers::SHIFT, ConsoleSwitch::RightDifficulty),
    ] {
        let events = [true, false].map(|pressed| UiEvent::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        });
        let state = gallery.frame(model, events, |_, _| {});
        assert!(
            state
                .output
                .commands
                .contains(&ShellCommand::Console(switch)),
            "{key:?} with {modifiers:?}"
        );
    }
    // A Mega Drive game ignores them.
    let mut other = gallery.frame(running(&EMPTY), press(Key::F7), |_, _| {});
    other
        .output
        .commands
        .retain(|command| matches!(command, ShellCommand::Console(_)));
    assert!(other.output.commands.is_empty());
}

#[test]
fn atari_2600_secam_console_disables_the_tv_type_switch() {
    let mut gallery = gallery();
    let state = gallery.settled(atari(&EMPTY, &SECAM_BOARD));
    for name in ["TV type Color", "TV type B&W"] {
        assert!(state.node(Role::Button, name).1.is_disabled(), "{name}");
    }
    assert!(
        !state
            .node(Role::Button, "Left difficulty A")
            .1
            .is_disabled()
    );
    state.dump("atari-console-bar-secam");
}

/// Settings schema and its defaults for the gallery.
struct GalleryOptions(
    Vec<top_host_api::OptionCategory>,
    Vec<top_host_api::OptionDef>,
);

impl top_host_api::OptionSet for GalleryOptions {
    fn categories(&self) -> &[top_host_api::OptionCategory] {
        &self.0
    }
    fn schema(&self) -> &[top_host_api::OptionDef] {
        &self.1
    }
    fn value(&self, key: &str) -> Option<&str> {
        self.1
            .iter()
            .find(|row| row.key == key)
            .map(|row| row.default.as_str())
    }
}

fn a2600_rows() -> GalleryOptions {
    let (categories, rows) = top_session::a2600_option_schema(true);
    GalleryOptions(categories, rows)
}

#[test]
fn atari_2600_cartridge_page_offers_schemes_and_says_which_one_runs() {
    use top_ui::settings::CartridgePage;

    let mut gallery = gallery();
    let mut window = SettingsWindow::default();
    let options = a2600_rows();
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let page = CartridgePage {
        a2600_scheme: true,
        choices: [
            ("auto", "Auto"),
            ("2K", "2K — 2 KiB, no banking"),
            ("4K", "4K — 4 KiB, no banking"),
            ("F8", "F8 — 8 KiB, two banks"),
            ("F6", "F6 — 16 KiB, four banks"),
            ("F4", "F4 — 32 KiB, eight banks"),
        ]
        .map(|(key, label)| (key.to_owned(), label.to_owned()))
        .to_vec(),
        selected: "auto".into(),
        in_use: "F8 — 8 KiB, two banks. Identified by the cartridge catalogue.".into(),
        ..CartridgePage::default()
    };
    let model = SettingsModel {
        options: &options,
        running_options: None,
        systems: &[top_ui::game_list::System::Atari2600],
        game_system: Some(top_ui::game_list::System::Atari2600),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Player,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        cartridge: Some(&page),
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    let mut draw = |gallery: &mut Gallery| {
        gallery.see().page([], |ui| {
            let opener = ui.button("Open");
            if !window.is_open() {
                window.open_cartridge(&opener, "asteroids".into(), "Asteroids".into());
            }
            window.show(ui, &model);
        })
    };
    draw(&mut gallery);
    let state = draw(&mut gallery);
    assert!(state.find(Role::ComboBox, "Cartridge scheme").is_some());
    assert!(state.find(Role::ComboBox, "Cartridge board").is_none());
    state.node(
        Role::Label,
        "F8 — 8 KiB, two banks. Identified by the cartridge catalogue.",
    );
    state.dump("atari-cartridge-scheme");
}

#[test]
fn atari_2600_settings_page_lists_the_console_rows() {
    let options = a2600_rows();
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let mut gallery = gallery();
    let mut window = SettingsWindow::default();
    let model = SettingsModel {
        options: &options,
        running_options: None,
        systems: &[top_ui::game_list::System::Atari2600],
        game_system: Some(top_ui::game_list::System::Atari2600),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Developer,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        cartridge: None,
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
        gallery.see().page(events, |ui| {
            let opener = ui.button("Open");
            if !window.is_open() {
                window.open_game(&opener, "asteroids".into(), "Asteroids".into());
            }
            window.show(ui, &model);
        })
    };
    draw(&mut gallery, vec![]);
    let state = draw(&mut gallery, vec![]);
    state.node(Role::DisclosureTriangle, "General");
    draw(
        &mut gallery,
        vec![state.click(Role::DisclosureTriangle, "Show advanced options")],
    );
    let state = draw(&mut gallery, vec![]);
    for label in [
        "TV standard",
        "TV type switch",
        "Power-on cartridge state",
        "ELF fast Arm",
    ] {
        assert!(
            state
                .tree
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(label) || node.value() == Some(label)),
            "{label}"
        );
    }
    state.dump("atari-console-settings");
}

#[test]
fn atari_2600_controllers_page_offers_the_pointing_devices_and_the_keyboard() {
    let options = a2600_rows();
    let jacks = options
        .1
        .iter()
        .find(|row| row.key == "a2600_port_1")
        .expect("the left jack row");
    for label in [
        "Trak-Ball",
        "Atari mouse",
        "Amiga mouse",
        "MindLink",
        "XG-1 light gun",
        "CompuMate keyboard",
    ] {
        assert!(
            jacks.values.iter().any(|value| value.label == label),
            "{label}"
        );
    }
    let global = BTreeMap::new();
    let per_game = BTreeMap::from([(
        "asteroids".to_owned(),
        BTreeMap::from([
            ("a2600_port_1".to_owned(), "trackball".to_owned()),
            ("a2600_port_2".to_owned(), "mindlink".to_owned()),
        ]),
    )]);
    let mut gallery = gallery();
    let mut window = SettingsWindow::default();
    let model = SettingsModel {
        options: &options,
        running_options: None,
        systems: &[top_ui::game_list::System::Atari2600],
        game_system: Some(top_ui::game_list::System::Atari2600),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Developer,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        cartridge: None,
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
        gallery.see().page(events, |ui| {
            let opener = ui.button("Open");
            if !window.is_open() {
                window.open_game(&opener, "asteroids".into(), "Asteroids".into());
            }
            window.show(ui, &model);
        })
    };
    draw(&mut gallery, vec![]);
    let state = draw(&mut gallery, vec![]);
    let page = state
        .find(Role::DisclosureTriangle, "Controls")
        .map(|(id, _)| id)
        .expect("the Atari 2600 Controls section");
    let click = UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_node: page,
        target_tree: TreeId::ROOT,
        data: None,
    });
    draw(&mut gallery, vec![click]);
    let state = draw(&mut gallery, vec![]);
    for label in ["Left jack", "Right jack", "Trak-Ball", "MindLink"] {
        assert!(
            state
                .tree
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(label) || node.value() == Some(label)),
            "{label}"
        );
    }
    state.dump("atari-controllers-settings");
}

#[test]
fn atari_2600_secam_console_ignores_the_tv_type_hotkey() {
    let mut gallery = gallery();
    let model = atari(&EMPTY, &SECAM_BOARD);
    gallery.settled(model);
    let state = gallery.frame(model, press(Key::F9), |_, _| {});
    assert!(
        !state
            .output
            .commands
            .iter()
            .any(|command| matches!(command, ShellCommand::Console(_)))
    );
}

/// The Pocket's BIOS, settings, controls and refusal screens.
#[test]
#[allow(clippy::too_many_lines)] // One fixture per screen.
fn the_pocket_bios_settings_controls_and_refusal_screens() {
    use top_ui::settings::{
        BindingEdit, BindingRow, BiosPage, BiosRow, ControlsPage, DeviceCatalog, HotkeyRow,
        PortBindings, Vibration, VibrationEdit,
    };

    let (categories, rows) = top_session::ngp_option_schema();
    let options = GalleryOptions(categories, rows);
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let row = |key, label, status: &str| BiosRow {
        key,
        label,
        status: status.into(),
        detail: "The 64 KiB BIOS. TopEmu identifies it by its SHA-1, not by its name.".into(),
        overridden: false,
        warning: true,
        alternative_boot: None,
        candidates: Vec::new(),
    };
    let bios = BiosPage {
        images: vec![],
        scan: None,
        folder: "/home/player/TopEmu/BIOS".into(),
        folder_overridden: false,
        note: None,
        rows: vec![
            row(
                "ngpc_bios",
                "Neo Geo Pocket Color BIOS",
                "Missing · The 64 KiB Neo Geo Pocket Color BIOS. TopEmu identifies it by its SHA-1, not by its name.",
            ),
            row(
                "ngp_bios",
                "Neo Geo Pocket BIOS",
                "bios.bin is the Neo Geo Pocket Color BIOS. Choose the Neo Geo Pocket one here.",
            ),
        ],
    };
    let action = |name: &str, key: &str, controller: &str| BindingRow {
        action: name.into(),
        keyboard: Some(key.into()),
        controller: Some(controller.into()),
        ..BindingRow::default()
    };
    let controls = ControlsPage {
        catalog: DeviceCatalog::default(),
        options: vec![],
        players: vec![],
        conflict: None,
        vibration: vec![Vibration {
            port: 0,
            unit: Some("Motor pack".into()),
            strength: 60,
            overrides: None,
            testable: true,
        }],
        keys: vec![],
        ports: vec![PortBindings {
            title: "Pocket pad".into(),
            device: None,
            rows: vec![
                action("Up", "Up", "Controller 1 D-pad up"),
                action("Down", "Down", "Controller 1 D-pad down"),
                action("Left", "Left", "Controller 1 D-pad left"),
                action("Right", "Right", "Controller 1 D-pad right"),
                action("B", "A", "Controller 1 South"),
                action("A", "S", "Controller 1 East"),
                action("Option", "Return", "Controller 1 Start"),
            ],
        }],
    };
    let hotkeys = [HotkeyRow {
        action: "Neo Geo Pocket Power".into(),
        key: None,
        warning: None,
    }];
    let mut gallery = gallery();
    let model = SettingsModel {
        options: &options,
        running_options: None,
        systems: &[top_ui::game_list::System::NeoGeoPocket],
        game_system: Some(top_ui::game_list::System::NeoGeoPocket),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Player,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        cartridge: None,
        folders: None,
        library: None,
        bios: Some(&bios),
        controls: Some(&controls),
        hotkeys: Some(&hotkeys),
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    for (scene, open) in [
        ("pocket-bios", 0),
        ("pocket-controls", 1),
        ("pocket-game", 2),
    ] {
        let mut window = SettingsWindow::default();
        let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
            gallery.see().page(events, |ui| {
                let opener = ui.button("Open");
                if !window.is_open() {
                    match open {
                        0 => window.open_bios_for(&opener, top_ui::game_list::System::NeoGeoPocket),
                        1 => window
                            .open_controls_for(&opener, top_ui::game_list::System::NeoGeoPocket),
                        _ => window.open_game(&opener, "pocket".into(), "Synthetic Pocket".into()),
                    }
                }
                window.show(ui, &model);
            })
        };
        draw(&mut gallery, vec![]);
        let state = draw(&mut gallery, vec![]);
        if open == 1 {
            // Every direction and button of the Pocket is listed, so each can be remapped.
            for action in ["Up", "Down", "Left", "Right", "B", "A", "Option"] {
                let name = format!("{action} on pocket pad");
                assert!(
                    state
                        .tree
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some(name.as_str())),
                    "{name} is a row of the Pocket pad"
                );
            }
            let name = "Vibration, Motor pack on pocket pad";
            let (_, slider) = state.node(Role::Slider, name);
            assert_eq!(slider.numeric_value(), Some(60.));
            let click = state.click(Role::Button, &format!("Test {name}"));
            draw(&mut gallery, vec![click]);
            draw(&mut gallery, vec![]);
            let test = BindingEdit::Vibration(0, VibrationEdit::Test);
            assert_eq!(window.take_edits(), [SettingsEdit::Binding(test)]);
        }
        if open == 0 {
            assert!(
                state.tree.nodes.iter().any(|(_, node)| {
                    node.label() == Some("Neo Geo Pocket Color BIOS")
                        || node.value() == Some("Neo Geo Pocket Color BIOS")
                }),
                "{scene}"
            );
        }
        state.dump(scene);
    }

    // A refusal that explains the missing firmware and where to add it.
    let lines = vec![
        "This game needs the Neo Geo Pocket Color BIOS, which was not found. Add it in Settings \
         \u{2192} BIOS, or, if you only have the monochrome BIOS, set this game's console to Neo \
         Geo Pocket in its settings."
            .to_owned(),
    ];
    let message = Message {
        title: "\u{201c}Synthetic Pocket\u{201d} did not start",
        lines: &lines,
        detail: Some("Neo Geo Pocket Color BIOS Missing"),
        action: Some("Open BIOS settings\u{2026}"),
        secondary: None,
        dismiss: None,
    };
    let running_model = running(&EMPTY);
    for _ in 0..2 {
        gallery.frame(running_model, [], |ui, _| {
            let _ = ask(ui, &message);
        });
    }
    let shown = gallery.see().frame(running_model, [], |ui, _| {
        let _ = ask(ui, &message);
    });
    shown.node(Role::Dialog, message.title);
    shown.dump("pocket-bios-refusal");
}

/// A small LSPC snapshot: a 97-sprite chain on the first 16 lines, one banked
/// fix cell, a dark pen and the shadow latch. Goldens are not in the repo.
/// Capture them with `TOP_UI_DUMP=<dir>` (see each test).
fn lspc_sample() -> top_host_api::LspcView {
    use top_host_api::{
        LSPC_FIX_COLUMNS, LSPC_FIX_ROWS, LspcFixBanking, LspcFixSource, LspcSpriteStore, LspcView,
    };
    let mut vram = vec![0_u8; 0x8800 * 2];
    let put = |vram: &mut [u8], index: usize, value: u16| {
        let at = index * 2;
        vram[at..at + 2].copy_from_slice(&value.to_be_bytes());
    };
    for index in 1..=97 {
        let control = if index == 1 { (0x1f0 << 7) | 1 } else { 0x40 };
        put(&mut vram, 0x8200 + index, control);
        let shrink = if index == 2 { 7 << 8 } else { 15 << 8 };
        put(&mut vram, 0x8000 + index, shrink);
        if index == 1 {
            put(&mut vram, 0x8400 + index, 32 << 7);
            put(&mut vram, index * 64, 0x0010);
            put(&mut vram, index * 64 + 1, 0x0108);
        }
    }
    put(&mut vram, 0x7000, (5 << 12) | 0x0123);
    let mut fix_banks = vec![0_u8; LSPC_FIX_ROWS * LSPC_FIX_COLUMNS];
    fix_banks[0] = 2;
    let mut palette = vec![0_u8; 0x4000];
    palette[0..2].copy_from_slice(&0x4f00_u16.to_be_bytes());
    palette[2..4].copy_from_slice(&0x8f00_u16.to_be_bytes());
    palette[0x2000..0x2002].copy_from_slice(&0x20f0_u16.to_be_bytes());
    LspcView {
        vram,
        palette,
        shadow: true,
        palette_bank: false,
        video_enabled: true,
        sprites_disabled: false,
        fix_disabled: false,
        animation: 3,
        animation_divider: 1,
        animation_speed: 7,
        substitution_disabled: false,
        mode_read: 0x1403,
        beam_line: 40,
        beam_dot: 100,
        hsync: false,
        vsync: false,
        vblank: false,
        fix_source: LspcFixSource::Cartridge,
        fix_banking: LspcFixBanking::PerTile,
        fix_banks,
        sprite_store: LspcSpriteStore::Cartridge,
        sprite_tiles: 32,
        fix_tiles: 4096,
    }
}

fn lspc_sprite() -> [[u8; 16]; 16] {
    let mut tile = [[0_u8; 16]; 16];
    tile[0] = [1; 16];
    tile[15] = [1; 16];
    for (index, row) in tile.iter_mut().enumerate() {
        row[0] = 1;
        row[15] = 1;
        row[index] = 2;
    }
    tile
}

fn lspc_fix_tile() -> [[u8; 8]; 8] {
    let mut tile = [[0_u8; 8]; 8];
    tile[3] = [3; 8];
    for row in &mut tile {
        row[3] = 3;
    }
    tile
}

fn lspc_page(page: top_ui::lspc::Page, sprite_index: u16) -> State {
    let view = lspc_sample();
    let sprite = lspc_sprite();
    let fix = lspc_fix_tile();
    let mut viewer = top_ui::lspc::Viewer::showing(page);
    viewer.sprite = sprite_index;
    let mut gallery = gallery();
    gallery.page([], |ui| {
        let _ = viewer.show(ui, &view, Some(&sprite), Some(&fix));
    });
    gallery.see().page([], |ui| {
        let _ = viewer.show(ui, &view, Some(&sprite), Some(&fix));
    })
}

#[test]
fn lspc_sprites_page_shows_the_chain_and_the_line_limit() {
    // GOLDEN: not stored in the repo. The orchestrator captures
    // `design-lspc-sprites.png` with TOP_UI_DUMP=<dir>.
    let state = lspc_page(top_ui::lspc::Page::Sprites, 2);
    state.node(Role::Label, "381 sprite control blocks");
    state.node(Role::Label, "Line 0: 97 sprites, past the 96 limit");
    state.node(
        Role::Label,
        "Sprite 2 sticky from 1  X 48  Y 16  height 1  H-shrink 7 (8 px)  V-shrink 0",
    );
    state.node(Role::Button, "Save PNG…");
    state.dump("lspc-sprites");
}

#[test]
fn lspc_fix_page_names_the_source_and_the_bank() {
    // GOLDEN: `design-lspc-fix.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = lspc_page(top_ui::lspc::Page::Fix, 1);
    state.node(Role::Label, "Fix source: cartridge S ROM");
    state.node(Role::Label, "Fix banking: per tile");
    state.node(Role::Label, "Column 0 row 0 tile $0123 palette 5 bank 2");
    state.node(Role::Button, "Save PNG…");
    state.dump("lspc-fix");
}

#[test]
fn lspc_palette_page_shows_both_banks_with_dark_and_shadow() {
    // GOLDEN: `design-lspc-palettes.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = lspc_page(top_ui::lspc::Page::Palettes, 1);
    state.node(Role::Label, "Shadow latch on");
    state.node(Role::Label, "Palette bank 0");
    state.node(Role::Label, "Palette bank 1");
    state.node(Role::Label, "Bank 0 palette 0 pen 1 $8F00 dark, shadow");
    state.node(Role::Button, "Save PNG…");
    state.dump("lspc-palettes");
}

#[test]
fn lspc_tile_page_shows_cartridge_c_rom_and_s_rom() {
    // GOLDEN: `design-lspc-tiles.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = lspc_page(top_ui::lspc::Page::Tiles, 1);
    state.node(Role::Label, "Sprite store: cartridge C ROM");
    state.node(Role::Label, "Fix store: cartridge S ROM");
    state.node(Role::Label, "Sprite tile 0");
    state.node(Role::Label, "Fix tile $0123 bank 2");
    state.node(Role::Button, "Save PNG…");
    state.dump("lspc-tiles");
}

#[test]
fn lspc_raster_page_shows_the_beam_and_auto_animation() {
    // GOLDEN: `design-lspc-raster.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = lspc_page(top_ui::lspc::Page::Raster, 1);
    state.node(Role::Label, "Beam line 40");
    state.node(Role::Label, "Beam dot 100");
    state.node(Role::Label, "Animation counter 3");
    state.node(Role::Label, "Animation speed 7");
    state.node(Role::Label, "Auto-animation on");
    state.node(Role::Label, "Raster read $1403");
    state.dump("lspc-raster");
}

/// The LCD grid and ghosting rows, and the same page while integrity mode
/// is on. Both stay available: a claim shows the raw picture itself.
#[test]
fn the_pocket_lcd_settings_are_on_the_console_page() {
    let (categories, rows) = top_session::ngp_option_schema();
    let options = GalleryOptions(categories, rows);
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let model = |integrity_mode| SettingsModel {
        options: &options,
        running_options: None,
        systems: &[top_ui::game_list::System::NeoGeoPocket],
        game_system: Some(top_ui::game_list::System::NeoGeoPocket),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Player,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode,
        cartridge: None,
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    let mut gallery = gallery();
    for (scene, integrity) in [("pocket-lcd-settings", false), ("pocket-lcd-strict", true)] {
        let mut window = SettingsWindow::default();
        let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
            gallery.see().page(events, |ui| {
                let opener = ui.button("Open");
                if !window.is_open() {
                    window.open_game(&opener, "pocket".into(), "Synthetic Pocket".into());
                }
                window.show(ui, &model(integrity));
            })
        };
        draw(&mut gallery, vec![]);
        let state = draw(&mut gallery, vec![]);
        draw(
            &mut gallery,
            vec![state.click(Role::DisclosureTriangle, "Video")],
        );
        let state = draw(&mut gallery, vec![]);
        for label in ["LCD grid", "LCD ghosting", "raw 160\u{00d7}152 picture"] {
            assert!(
                state.tree.nodes.iter().any(|(_, node)| {
                    node.label().is_some_and(|text| text.contains(label))
                        || node.value().is_some_and(|text| text.contains(label))
                        || node.description().is_some_and(|text| text.contains(label))
                }),
                "{scene} shows {label}"
            );
        }
        if integrity {
            // Final presentation stays editable. The session, not this page,
            // shows the raw picture while a claim is held.
            for name in ["LCD grid", "LCD ghosting"] {
                assert!(
                    !state.node(Role::CheckBox, name).1.is_disabled(),
                    "{name} stays available in integrity mode"
                );
            }
        }
        state.dump(scene);
    }
}

#[allow(clippy::too_many_lines)] // Keep the YM2610 fixture fields together.
fn ym2610_sample(cartridge: bool) -> top_host_api::Ym2610Debug {
    use top_host_api::{
        MdFmChannel, MdFmEnvelopeStage, MdFmOperator, MdFmPitch, MdFmTimer, Time,
        Ym2610AdpcmADebug, Ym2610AdpcmAVoice, Ym2610AdpcmBDebug, Ym2610CommandLogEntry,
        Ym2610Debug, Ym2610MixControl, Ym2610MixSource, Ym2610SoundPlayerStatus, Ym2610SsgChannel,
        Ym2610SsgDebug, Ym2610VgmStatus,
    };
    let op = MdFmOperator {
        phase: 0x12345,
        phase_increment: 0x00420,
        output: 512,
        manual_key: true,
        key: true,
        envelope_stage: MdFmEnvelopeStage::Decay,
        envelope_level: 120,
        effective_attenuation: 184,
        registers: [0x31, 0x08, 0x1f, 0x0c, 0x04, 0x2f, 0x00],
    };
    let fm_channel = |f_number, block, algorithm, output| MdFmChannel {
        pitch: MdFmPitch { f_number, block },
        algorithm,
        feedback: 5,
        pan: [true, true],
        am_sensitivity: 1,
        pm_sensitivity: 2,
        output,
        operators: [op; 4],
    };
    let mut voices = [Ym2610AdpcmAVoice {
        active: false,
        level: 0x1f,
        pan: [true, true],
        start_addr: 0,
        end_addr: 0x00_00ff,
        current_addr: 0,
        predictor: 0,
        step_index: 0,
        end_flag: false,
        masked: false,
    }; 6];
    voices[0] = Ym2610AdpcmAVoice {
        active: true,
        level: 28,
        pan: [true, true],
        start_addr: 0x01_0000,
        end_addr: 0x01_3fff,
        current_addr: 0x01_1420,
        predictor: 640,
        step_index: 12,
        end_flag: false,
        masked: false,
    };
    voices[1].end_flag = true;
    let (board_name, tick_hz, chip_hz, adpcm_b, mix, vgm) = if cartridge {
        (
            "Neo Geo MVS",
            1_536_000_000,
            8_000_000,
            Some(Ym2610AdpcmBDebug {
                active: true,
                repeat: true,
                pan: [true, true],
                level: 224,
                delta_n: 0x4800,
                start_addr: 0x04_0000,
                end_addr: 0x05_7fff,
                play_start_addr: 0x04_0000,
                play_end_addr: 0x05_7fff,
                current_addr: 0x04_8200,
                output: 1200,
                step: 254,
                end_flag: false,
                masked: false,
            }),
            Ym2610MixControl::default(),
            Ym2610VgmStatus {
                recording: false,
                write_count: 148,
                duration_ticks: 1_536_000_000 * 3 / 2,
                tick_hz: 1_536_000_000,
                chip_hz: 8_000_000,
                has_adpcm_b: true,
                dropped: 0,
            },
        )
    } else {
        (
            "Neo Geo CD",
            top_core::ngcd::NgcdTimebase::TICKS_PER_SECOND,
            8_056_000,
            None,
            Ym2610MixControl::default()
                .with_muted(Ym2610MixSource::Ssg(0), true)
                .with_solo(Ym2610MixSource::Fm(0), true),
            Ym2610VgmStatus {
                recording: true,
                write_count: 42,
                duration_ticks: top_core::ngcd::NgcdTimebase::TICKS_PER_SECOND / 2,
                tick_hz: top_core::ngcd::NgcdTimebase::TICKS_PER_SECOND,
                chip_hz: 8_056_000,
                has_adpcm_b: false,
                dropped: 0,
            },
        )
    };
    Ym2610Debug {
        cut: Time::ngcd(25_952_256),
        board_name,
        tick_hz,
        chip_hz,
        selected_bank: 0,
        selected_reg: 0x28,
        busy: false,
        busy_clocks: 0,
        irq: true,
        timer_control: 0x0f,
        timer_a: MdFmTimer {
            preload: 0x380,
            counter: 0x040,
            running: true,
            overflow: true,
        },
        timer_b: MdFmTimer {
            preload: 0xc0,
            counter: 0x200,
            running: true,
            overflow: false,
        },
        lfo_enabled: true,
        lfo_rate: 4,
        lfo_phase: 32,
        fm_channels: [
            fm_channel(0x28a, 4, 4, 420),
            fm_channel(0x310, 3, 2, -180),
            fm_channel(0x220, 5, 7, 96),
            fm_channel(0x1f0, 2, 0, 0),
        ],
        ch2_split_pitches: [
            MdFmPitch {
                f_number: 0x200,
                block: 3,
            },
            MdFmPitch {
                f_number: 0x240,
                block: 3,
            },
            MdFmPitch {
                f_number: 0x280,
                block: 3,
            },
        ],
        ssg: Ym2610SsgDebug {
            channels: [
                Ym2610SsgChannel {
                    period: 0x120,
                    counter: 0x040,
                    tone_enabled: true,
                    noise_enabled: false,
                    envelope_mode: false,
                    volume: 14,
                    polarity: true,
                    output: 11_976,
                },
                Ym2610SsgChannel {
                    period: 0x090,
                    counter: 0x010,
                    tone_enabled: true,
                    noise_enabled: true,
                    envelope_mode: true,
                    volume: 0,
                    polarity: false,
                    output: 0,
                },
                Ym2610SsgChannel {
                    period: 0,
                    counter: 0,
                    tone_enabled: false,
                    noise_enabled: false,
                    envelope_mode: false,
                    volume: 0,
                    polarity: false,
                    output: 0,
                },
            ],
            mixer_reg: 0x2c,
            noise_period: 12,
            noise_counter: 4,
            noise_lfsr: 0x1a2b3,
            noise_output: true,
            env_period: 0x0400,
            env_counter: 0x0100,
            env_shape: 0x0c,
            env_position: 10,
            env_level: 10,
        },
        adpcm_a: Ym2610AdpcmADebug {
            master_level: 63,
            end_flags: 0x02,
            end_mask: 0x00,
            voices,
        },
        adpcm_b,
        mix,
        player: Ym2610SoundPlayerStatus {
            command: 0x24,
            reply: 0xa4,
            nmi_enabled: true,
            z80_released: true,
            sound_bus_held: false,
            hold_68000: cartridge,
            recent_commands: vec![
                Ym2610CommandLogEntry {
                    at: Time::ngcd(1_000),
                    command: 0x02,
                    reply_before: 0x00,
                },
                Ym2610CommandLogEntry {
                    at: Time::ngcd(20_000),
                    command: 0x24,
                    reply_before: 0x82,
                },
            ],
        },
        vgm,
    }
}

fn ym2610_page(cartridge: bool) -> State {
    let view = ym2610_sample(cartridge);
    let mut panel = top_ui::debugger::Ym2610Panel::new();
    let mut gallery = gallery();
    gallery.page([], |ui| {
        let _ = panel.show(ui, &view, None);
    });
    gallery.see().page([], |ui| {
        let _ = panel.show(ui, &view, None);
    })
}

#[test]
fn ym2610_cartridge_panel_shows_fm_ssg_adpcm_a_adpcm_b_and_player() {
    // GOLDEN: not stored in the repo. The orchestrator captures
    // `design-ym2610-cartridge.png` with TOP_UI_DUMP=<dir>.
    let state = ym2610_page(true);
    state.node(Role::Label, "YM2610 (OPNB)");
    state.node(Role::Label, "FM (4 channels)");
    state.node(Role::Label, "SSG (3 channels)");
    state.node(Role::Label, "ADPCM-A (6 voices)");
    state.node(Role::Label, "ADPCM-B");
    state.node(Role::Label, "Sound-command player");
    state.node(Role::CheckBox, "Hold 68000 (sound test)");
    state.node(Role::Button, "Send command");
    state.node(Role::Label, "VGM capture");
    state.node(Role::Button, "Save VGM…");
    state.node(Role::Button, "Save VGZ…");
    state.dump("ym2610-cartridge");
}

#[test]
fn ym2610_ngcd_panel_shows_mute_solo_and_vgm_recording() {
    // GOLDEN: not stored in the repo. The orchestrator captures
    // `design-ym2610-ngcd.png` with TOP_UI_DUMP=<dir>.
    let state = ym2610_page(false);
    state.node(Role::Label, "YM2610 (OPNB)");
    state.node(Role::Button, "Reset mute / solo");
    state.node(Role::Label, "ADPCM-B is not wired on Neo Geo CD.");
    state.node(Role::Button, "Stop VGM capture");
    state.dump("ym2610-ngcd");
}

#[allow(clippy::too_many_lines)] // One synthetic fixture covering all system panel sections.
fn neogeo_system_sample(is_mvs: bool) -> top_host_api::NeoSystemDebug {
    use top_host_api::{
        NeoBackupDebug, NeoBackupSlotDebug, NeoBanksDebug, NeoCabinetDebug, NeoCardDebug,
        NeoCardNghGroup, NeoCardSaveEntry, NeoDebugDipsDebug, NeoDipClass, NeoDipSwitch,
        NeoDipsDebug, NeoLatchIrqDebug, NeoProtectionDebug, NeoProtectionField, NeoProtectionValue,
        NeoRtcDebug, NeoSystemDebug, Time,
    };
    let switches = [
        NeoDipSwitch {
            bit: 0,
            switch_num: 1,
            name: "Setting mode",
            class: NeoDipClass::Boot,
            on: false,
            boot_on: false,
        },
        NeoDipSwitch {
            bit: 1,
            switch_num: 2,
            name: "Cabinet / coin chutes",
            class: NeoDipClass::Boot,
            on: false,
            boot_on: false,
        },
        NeoDipSwitch {
            bit: 2,
            switch_num: 3,
            name: "Mahjong panel",
            class: NeoDipClass::Boot,
            on: false,
            boot_on: false,
        },
        NeoDipSwitch {
            bit: 3,
            switch_num: 4,
            name: "Link ID bit 0",
            class: NeoDipClass::Boot,
            on: false,
            boot_on: false,
        },
        NeoDipSwitch {
            bit: 4,
            switch_num: 5,
            name: "Link ID bit 1",
            class: NeoDipClass::Boot,
            on: false,
            boot_on: false,
        },
        NeoDipSwitch {
            bit: 5,
            switch_num: 6,
            name: "Link enable",
            class: NeoDipClass::Boot,
            on: false,
            boot_on: false,
        },
        NeoDipSwitch {
            bit: 6,
            switch_num: 7,
            name: "Free play",
            class: NeoDipClass::Live,
            on: true,
            boot_on: false,
        },
        NeoDipSwitch {
            bit: 7,
            switch_num: 8,
            name: "Freeze",
            class: NeoDipClass::Live,
            on: false,
            boot_on: false,
        },
    ];
    let slots = (0u8..8)
        .map(|slot| NeoBackupSlotDebug {
            slot,
            ngh: if slot == 0 { 0x0250 } else { 0x0000 },
            block: u16::from(slot == 0),
            start_date: if slot == 0 {
                [0x26, 0x12, 0x18, 0x05]
            } else {
                [0; 4]
            },
            soft_dips: if slot == 0 {
                [
                    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00,
                    0x00, 0x00, 0x00,
                ]
            } else {
                [0; 16]
            },
            game_name: if slot == 0 {
                String::from("SYNTHETIC GAME")
            } else {
                String::new()
            },
        })
        .collect();
    NeoSystemDebug {
        cut: if is_mvs {
            Time::ng_mvs(25_952_256)
        } else {
            Time::ng_aes(6_488_064_000)
        },
        board_name: if is_mvs { "Neo Geo MVS" } else { "Neo Geo AES" },
        is_mvs,
        tick_hz: if is_mvs {
            1_536_000_000
        } else {
            386_685_264_000
        },
        latch_irq: NeoLatchIrqDebug {
            latch_bits: if is_mvs { 0xfa } else { 0xba },
            shadow: false,
            cartridge_vectors: true,
            cartridge_source: true,
            sram_writable: is_mvs,
            palette_bank: false,
            irq_flops: 0x04,
            irq_level: 1,
            watchdog_due: 207_617_920,
        },
        dips: is_mvs.then_some(NeoDipsDebug {
            raw: 0xbf,
            boot_raw: 0xff,
            switches,
        }),
        cabinet: is_mvs.then_some(NeoCabinetDebug {
            fit_lockouts: true,
            fit_extra_coins: true,
            coil: [false, false],
            counts: [12, 3],
            lockout: [false, false],
            coins: 0,
            service: false,
            test: false,
        }),
        backup: is_mvs.then_some(NeoBackupDebug {
            signature_present: true,
            signature: *b"BACKUP RAM OK\0\0\0",
            credits_bcd: [0x02, 0x01],
            cabinet_settings: [0; 13],
            date_bytes: [0x26, 0x12, 0x19, 0x06],
            selected_slot: 0,
            marquee_state: 1,
            slots,
            bookkeeping_nonzero: true,
            bookkeeping_prefix: [
                0x10, 0x20, 0x30, 0x40, 0x00, 0x00, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        }),
        rtc: is_mvs.then_some(NeoRtcDebug {
            year: 26,
            month: 12,
            day: 19,
            weekday: 6,
            hour: 1,
            minute: 23,
            second: 45,
            command: 0x3,
            shift_register: 0x0026_1219_2345,
            mode: "Time read",
            pulse_kind: "Wave",
            interval: 0,
            held: false,
            test_mode: false,
            pins: 0,
            tp_high: true,
            data_out_high: false,
            synced: 25_952_256,
        }),
        card: NeoCardDebug {
            inserted: true,
            write_protected: !is_mvs,
            bank: 0,
            lock1_q2: false,
            lock2_q3: true,
            writable: is_mvs,
            normal_space_q4: true,
            size_word: 0x1000,
            fat_checksums: [0xaa, 0x55],
            user_name_flag: 1,
            user_name: String::from("PLAYER 1"),
            magic: [0; 16],
            region: 2,
            saves_by_ngh: vec![
                NeoCardNghGroup {
                    ngh: 0x0055,
                    saves: vec![NeoCardSaveEntry {
                        save_number: 0,
                        ngh: 0x0055,
                        first_block: 0x04,
                    }],
                },
                NeoCardNghGroup {
                    ngh: 0x0242,
                    saves: vec![
                        NeoCardSaveEntry {
                            save_number: 1,
                            ngh: 0x0242,
                            first_block: 0x06,
                        },
                        NeoCardSaveEntry {
                            save_number: 2,
                            ngh: 0x0242,
                            first_block: 0x09,
                        },
                    ],
                },
            ],
            free_entries: 13,
        },
        banks: NeoBanksDebug {
            cartridge_present: true,
            active_slot: 0,
            slot_count: 1,
            p_bank: 2,
            p_bank_base: 0x30_0000,
            z80_banks: [30, 14, 6, 2],
            z80_source_cartridge: true,
            fix_source_cartridge: true,
            fix_bank: "Per line",
            link_status: is_mvs.then_some(0x08),
        },
        protection: if is_mvs {
            NeoProtectionDebug {
                chip: String::from("Metal Slug X serial"),
                summary: Some(String::from("HACK-0028 enabled")),
                fields: vec![
                    NeoProtectionField {
                        key: "command",
                        label: "Command",
                        value: NeoProtectionValue::Hex(0x0fff, 4),
                    },
                    NeoProtectionField {
                        key: "counter",
                        label: "Counter",
                        value: NeoProtectionValue::Decimal(42),
                    },
                    NeoProtectionField {
                        key: "workram_hack_enabled",
                        label: "HACK-0028 enabled",
                        value: NeoProtectionValue::Bool(true),
                    },
                ],
            }
        } else {
            NeoProtectionDebug {
                chip: String::from("KOF98 overlay"),
                summary: Some(String::from("Header (NEO-)")),
                fields: vec![NeoProtectionField {
                    key: "overlay_mode",
                    label: "Overlay mode",
                    value: NeoProtectionValue::Text("Header (NEO-)"),
                }],
            }
        },
        debug_dips: NeoDebugDipsDebug {
            pointer: is_mvs.then_some(0x0010_fd80),
            values: is_mvs.then_some([0x12, 0x34]),
            session_gated: true,
        },
    }
}

fn neogeo_system_page(is_mvs: bool) -> State {
    let view = neogeo_system_sample(is_mvs);
    let mut panel = top_ui::debugger::NeoSystemPanel::new();
    let mut gallery = gallery();
    gallery.page([], |ui| {
        let _ = panel.show(ui, &view);
    });
    gallery.see().page([], |ui| {
        let _ = panel.show(ui, &view);
    })
}

#[test]
fn neogeo_system_mvs_panel_shows_dips_backup_rtc_card_protection_and_debug_dips() {
    // GOLDEN: not stored in the repo. The orchestrator captures
    // `design-neogeo-system-mvs.png` with TOP_UI_DUMP=<dir>.
    let state = neogeo_system_page(true);
    state.node(Role::Label, "Neo Geo system");
    state.node(Role::Label, "Hard DIP switches");
    state.node(Role::CheckBox, "SW7 ON");
    state.node(Role::CheckBox, "SW8 OFF");
    state.node(Role::Label, "Debug DIPs ($00010E)");
    state.node(Role::Button, "Write debug DIPs");
    state.node(Role::Label, "Cabinet & backup RAM");
    state.node(Role::Label, "RTC (uPD4990A)");
    state.node(Role::Label, "Memory card (2 KiB JEIDA)");
    state.node(Role::Label, "Banks, active slot & protection");
    state.dump("neogeo-system-mvs");
}

#[test]
fn neogeo_system_aes_panel_shows_card_banks_and_generic_protection() {
    // GOLDEN: not stored in the repo. The orchestrator captures
    // `design-neogeo-system-aes.png` with TOP_UI_DUMP=<dir>.
    let state = neogeo_system_page(false);
    state.node(Role::Label, "Neo Geo system");
    state.node(Role::Label, "AES has no hard DIP switches.");
    state.node(Role::Label, "AES has no cabinet outputs or backup RAM.");
    state.node(Role::Label, "AES has no uPD4990A calendar chip.");
    state.node(
        Role::Label,
        "No valid work-RAM pointer at cartridge header $00010E.",
    );
    state.node(Role::Label, "Memory card (2 KiB JEIDA)");
    state.node(Role::Label, "Banks, active slot & protection");
    state.dump("neogeo-system-aes");
}

/// The optional HLE BIOS row states its known limits (setup screens, shutdown
/// and resume, BIOS-dependent internals) and locks when integrity mode is on.
#[test]
fn the_pocket_hle_bios_setting_states_its_limits_and_locks_under_integrity() {
    let (categories, rows) = top_session::ngp_option_schema();
    let options = GalleryOptions(categories, rows);
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let model = |integrity_mode| SettingsModel {
        options: &options,
        running_options: None,
        systems: &[top_ui::game_list::System::NeoGeoPocket],
        game_system: Some(top_ui::game_list::System::NeoGeoPocket),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Developer,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode,
        cartridge: None,
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    let mut gallery = gallery();
    for (scene, integrity) in [("pocket-hle-settings", false), ("pocket-hle-strict", true)] {
        let mut window = SettingsWindow::default();
        let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
            gallery.see().page(events, |ui| {
                let opener = ui.button("Open");
                if !window.is_open() {
                    window.open_game(&opener, "pocket".into(), "Synthetic Pocket".into());
                }
                window.show(ui, &model(integrity));
            })
        };
        draw(&mut gallery, vec![]);
        let state = draw(&mut gallery, vec![]);
        draw(
            &mut gallery,
            vec![state.click(Role::DisclosureTriangle, "Show advanced options")],
        );
        let state = draw(&mut gallery, vec![]);
        for label in [
            "HLE BIOS",
            "no BIOS setup screens",
            "shutdown and resume",
            "BIOS-specific internals",
            "Hardcore, Ranked and Verify",
        ] {
            assert!(
                state.tree.nodes.iter().any(|(_, node)| {
                    node.label().is_some_and(|text| text.contains(label))
                        || node.value().is_some_and(|text| text.contains(label))
                        || node.description().is_some_and(|text| text.contains(label))
                }),
                "{scene} shows {label}"
            );
        }
        let hle_box = state.node(Role::CheckBox, "HLE BIOS").1;
        if integrity {
            assert!(
                hle_box.is_disabled(),
                "HLE BIOS must be disabled in integrity mode"
            );
        } else {
            assert!(
                !hle_box.is_disabled(),
                "HLE BIOS stays editable outside integrity mode"
            );
        }
        state.dump(scene);
    }
}

#[test]
fn pocket_music_gallery() {
    use std::path::Path;
    use std::time::Instant;
    use top_ui::music::Music;

    let dir = tempfile::tempdir().unwrap();
    let now = Instant::now();
    let mut gallery = Gallery {
        scale: Some(1.),
        ..Gallery::default()
    };
    let mut music = Music::new(dir.path().join("backup"));
    let mut draw = |ui: &mut egui::Ui| {
        music.show(ui, now, 0, false);
    };
    gallery.page([], &mut draw);
    let initial = gallery.page([], &mut draw);
    gallery.page([initial.click(Role::Button, "New")], &mut draw);
    let menu = gallery.see().page([], &mut draw);
    menu.node(Role::Button, "Neo Geo Pocket");
    menu.dump("pocket-music-target-menu");

    gallery.page([menu.click(Role::Button, "Neo Geo Pocket")], &mut draw);
    let workspace = gallery.see().page([], &mut draw);
    workspace.node(
        Role::GridCell,
        "Tone 1 row 0x00 note ..., instrument .., volume .., effects ....",
    );
    workspace.node(
        Role::GridCell,
        "DAC R row 0x00 note ..., instrument .., volume .., effects ....",
    );
    let samples = workspace.node(Role::Button, "Samples").1.bounds().unwrap();
    let import = workspace
        .node(Role::Button, "Import WAV…")
        .1
        .bounds()
        .unwrap();
    assert!(import.y0 >= samples.y1);
    workspace.dump("pocket-music-workspace");

    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../top-music/tests/fixtures/ngp.topsong");
    let mut loaded = Music::new(dir.path().join("backup-fixture"));
    loaded.open(fixture, now);
    let mut draw_loaded = |ui: &mut egui::Ui| {
        loaded.show(ui, now, 0, false);
    };
    gallery.page([], &mut draw_loaded);
    let populated = gallery.see().page([], &mut draw_loaded);
    populated.node(
        Role::GridCell,
        "Tone 1 row 0x00 note A-4, instrument 00, volume .., effects 2102",
    );
    populated.node(
        Role::GridCell,
        "DAC L row 0x02 note C-4, instrument 01, volume .., effects ....",
    );
    populated.dump("pocket-music-fixture");
}

fn k2ge_put_word(buf: &mut [u8], at: usize, value: u16) {
    buf[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn k2ge_fill_palettes(a: &mut [u8]) {
    // Native RGB444 palettes (16 palettes × 4 words per layer).
    const LAYER_SWATCHES: [[u16; 4]; 3] = [
        [0x000, 0x04f, 0x0af, 0xfff], // Sprites (warm orange/gold/white)
        [0x000, 0x482, 0x8c4, 0xdf9], // Plane 1 (greens/teal)
        [0x000, 0x934, 0xd68, 0xfbc], // Plane 2 (blues/cyan)
    ];
    // Compatibility RGB444 banks ($8380, $83A0, $83C0): warm bank 0, cool bank 1.
    const WARM: [u16; 8] = [0xefd, 0xcda, 0xa97, 0x875, 0x654, 0x433, 0x222, 0x101];
    const COOL: [u16; 8] = [0xffe, 0xeda, 0xcb7, 0x995, 0x764, 0x543, 0x322, 0x111];
    // Background ($83E0) and Window ($83F0) palettes.
    const BG_WORDS: [u16; 8] = [0x112, 0x235, 0x343, 0x523, 0x245, 0x435, 0x542, 0x000];
    const WIN_WORDS: [u16; 8] = [0x000, 0x222, 0x314, 0x134, 0x421, 0x241, 0x444, 0x888];

    // Shade LUTs for all three layers (LUT 0 and LUT 1).
    for layer in 0..3 {
        let base = 0x100 + 8 * layer;
        a[base + 1] = 2;
        a[base + 2] = 5;
        a[base + 3] = 7;
        a[base + 5] = 1;
        a[base + 6] = 4;
        a[base + 7] = 6;
    }

    for (layer, base_words) in LAYER_SWATCHES.into_iter().enumerate() {
        for pal in 0..16_usize {
            let tint = u16::try_from(pal & 7).unwrap_or(0);
            for (code, word) in base_words.into_iter().enumerate() {
                let shifted = if code == 0 {
                    word
                } else {
                    let r = ((word & 15) + tint) & 15;
                    let g = (((word >> 4) & 15) + (tint >> 1)) & 15;
                    let b = (((word >> 8) & 15) + (7 - tint)) & 15;
                    r | (g << 4) | (b << 8)
                };
                k2ge_put_word(a, 0x200 + 0x80 * layer + 2 * (4 * pal + code), shifted);
            }
        }
    }

    for layer in 0..3 {
        let base = 0x200 + 0x180 + 0x20 * layer;
        for shade in 0..8 {
            k2ge_put_word(a, base + 2 * shade, WARM[shade]);
            k2ge_put_word(a, base + 2 * (8 + shade), COOL[shade]);
        }
    }

    for index in 0..8 {
        k2ge_put_word(a, 0x200 + 0x1e0 + 2 * index, BG_WORDS[index]);
        k2ge_put_word(a, 0x200 + 0x1f0 + 2 * index, WIN_WORDS[index]);
    }
}

fn k2ge_fill_patterns_and_maps(a: &mut [u8]) {
    let put_tile = |buf: &mut [u8], index: usize, rows: [u16; 8]| {
        for (y, word) in rows.into_iter().enumerate() {
            k2ge_put_word(buf, 0x2000 + index * 16 + y * 2, word);
        }
    };
    // Synthetic 8×8 2bpp patterns (each row word has leftmost pixel in bits 15:14).
    put_tile(
        a,
        1,
        [
            0x5555, 0x6006, 0x5805, 0x53c5, 0x53c5, 0x5085, 0x6006, 0x5555,
        ],
    );
    put_tile(
        a,
        2,
        [
            0x9999, 0x6666, 0x9999, 0x6666, 0x9999, 0x6666, 0x9999, 0x6666,
        ],
    );
    put_tile(
        a,
        3,
        [
            0x5555, 0xaaaa, 0xffff, 0x0000, 0x5555, 0xaaaa, 0xffff, 0x0000,
        ],
    );
    put_tile(
        a,
        4,
        [
            0x03c0, 0x0ff0, 0x3ff3, 0x3cf3, 0x3cf3, 0x3ff3, 0x0ff0, 0x03c0,
        ],
    );
    put_tile(
        a,
        5,
        [
            0xffff, 0xc003, 0xc3c3, 0xcff3, 0xcff3, 0xc3c3, 0xc003, 0xffff,
        ],
    );
    for extra in 6..32_usize {
        let pattern = u16::try_from((extra * 0x1357) & 0xffff).unwrap_or(0);
        put_tile(
            a,
            extra,
            [
                pattern,
                pattern.rotate_left(2),
                pattern.rotate_left(4),
                pattern.rotate_left(6),
                pattern.rotate_right(6),
                pattern.rotate_right(4),
                pattern.rotate_right(2),
                pattern,
            ],
        );
    }

    // Plane 1 map ($9000): deterministic 4-tile cycle across all 32×32 cells.
    for row in 0..32_usize {
        for col in 0..32_usize {
            let cell = row * 32 + col;
            let tile = u16::try_from((row + col) % 4 + 1).unwrap_or(1);
            let pal = u16::try_from((row + col) % 4 + 1).unwrap_or(1);
            let shade = if (row / 4 + col / 4) % 2 == 1 {
                0x2000
            } else {
                0
            };
            k2ge_put_word(a, 0x1000 + 2 * cell, tile | (pal << 9) | shade);
        }
    }

    // Plane 2 map ($9800): 2-tile checkerboard using tiles 3 and 5.
    for row in 0..32_usize {
        for col in 0..32_usize {
            let cell = row * 32 + col;
            let tile = if (row + col).is_multiple_of(2) {
                3_u16
            } else {
                5_u16
            };
            let flip = if cell == 0 { 0x8000 } else { 0 };
            k2ge_put_word(a, 0x1800 + 2 * cell, tile | (2 << 9) | flip);
        }
    }
}

/// Synthetic K1GE/K2GE snapshot for the Pocket graphics viewer gallery:
/// geometric tiles, scrolled Plane 1 and wrapped Plane 2 maps with a clipped
/// window, multi-sprite chains (including a hidden chain head and a wrapped
/// edge sprite), native palettes, compatibility palettes, and shade LUTs.
/// Goldens are not stored in the repo; capture with `TOP_UI_DUMP=<dir>`.
fn k2ge_sample(chip: top_host_api::NgpChip, compatibility: bool) -> top_host_api::NgpVideoView {
    use top_host_api::{NGP_APERTURE_LEN, NgpLatched, NgpRaster, NgpVideoView};

    let mut a = vec![0_u8; NGP_APERTURE_LEN];
    // Window 8,12 – 152,140, outside index 2, global sprite offset (4,2), Plane 2 in front.
    a[0x02] = 8;
    a[0x03] = 12;
    a[0x04] = 144;
    a[0x05] = 128;
    a[0x12] = 2;
    a[0x20] = 4;
    a[0x21] = 2;
    a[0x30] = 0x80;
    // Plane 1 scroll (24,16); Plane 2 scroll (200,180) wraps both map seams.
    a[0x32] = 24;
    a[0x33] = 16;
    a[0x34] = 200;
    a[0x35] = 180;
    // Background enabled (control 10), index 1.
    a[0x118] = 0x81;
    if compatibility {
        a[0x7e2] = 0x80;
    }

    k2ge_fill_palettes(&mut a);
    k2ge_fill_patterns_and_maps(&mut a);

    // Sprite records ($8800) and native selectors ($8C00):
    // 0..=2 form a 3-sprite HV chain; 3 (hidden) + 4 form a 2-sprite chain; 5 wraps X=252.
    let sprite_records: [(usize, u16, u8, u8, u8); 6] = [
        (0, 4 | (3 << 11), 20, 24, 0),
        (1, 5 | 0x400 | (3 << 11), 8, 24, 1),
        (2, 4 | 0x600 | (3 << 11), 0, 8, 2),
        (3, 1, 80, 60, 0),
        (4, 4 | 0x400 | (2 << 11), 8, 60, 3),
        (5, 5 | (1 << 11), 248, 40, 4),
    ];
    for (idx, attr, x, y, pal) in sprite_records {
        k2ge_put_word(&mut a, 0x800 + 4 * idx, attr);
        a[0x800 + 4 * idx + 2] = x;
        a[0x800 + 4 * idx + 3] = y;
        a[0xc00 + idx] = pal;
    }

    let raster = NgpRaster {
        line: 40,
        terminal: 198,
        control: 0xc0,
        h_counter: 0x30,
        status: 0,
        hblank_pin: false,
        drawing: true,
        rendered: 64,
        latched: NgpLatched {
            window_origin: [8, 12],
            window_size: [144, 128],
            scroll: [24, 16, 200, 180],
            sprite_offset: [4, 2],
            plane2_front: true,
            background: 0x81,
            outside: 2,
        },
    };
    NgpVideoView::decode(chip, &a, raster).unwrap()
}

fn k2ge_page(
    chip: top_host_api::NgpChip,
    compatibility: bool,
    page: top_ui::k2ge::Page,
    configure: impl FnOnce(&mut top_ui::k2ge::Viewer),
) -> State {
    let view = k2ge_sample(chip, compatibility);
    let mut viewer = top_ui::k2ge::Viewer::showing(page);
    configure(&mut viewer);
    let mut gallery = gallery();
    gallery.page([], |ui| {
        let _ = viewer.show(ui, &view);
    });
    gallery.see().page([], |ui| {
        let _ = viewer.show(ui, &view);
    })
}

#[test]
fn k2ge_tile_sheet_gallery() {
    // GOLDEN: `design-k2ge-tiles.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = k2ge_page(
        top_host_api::NgpChip::K2ge,
        false,
        top_ui::k2ge::Page::Tiles,
        |viewer| viewer.tile = 1,
    );
    state.node(Role::Label, "K2GE graphics");
    state.node(Role::Label, "Palettes native colour");
    state.node(
        Role::Label,
        "512 shared 8×8 tiles ($A000–$BFFF) · 2bpp, pixel 0 is transparent.",
    );
    state.node(
        Role::Label,
        "Tile $001 (1) · VRAM $A010 · Plane 1: 256 · Plane 2: 0 · Sprites: 0",
    );
    state.node(Role::Button, "Save PNG…");
    state.dump("k2ge-tiles");
}

#[test]
fn k2ge_planes_gallery() {
    // GOLDEN: `design-k2ge-plane1.png` and `design-k2ge-plane2.png` via TOP_UI_DUMP.
    let plane1 = k2ge_page(
        top_host_api::NgpChip::K2ge,
        false,
        top_ui::k2ge::Page::Planes,
        |viewer| viewer.plane = 0,
    );
    plane1.node(Role::Label, "Plane 1 · scroll 24, 16 · rear");
    plane1.node(
        Role::Label,
        "Plane 1 cell (0,0) · VRAM $9000 · tile $001 · palette 1 · flip none",
    );
    plane1.node(Role::Button, "Save PNG…");
    plane1.dump("k2ge-plane1");

    let plane2 = k2ge_page(
        top_host_api::NgpChip::K2ge,
        false,
        top_ui::k2ge::Page::Planes,
        |viewer| viewer.plane = 1,
    );
    plane2.node(Role::Label, "Plane 2 · scroll 200, 180 · front");
    plane2.node(
        Role::Label,
        "Plane 2 cell (0,0) · VRAM $9800 · tile $003 · palette 2 · flip H",
    );
    plane2.node(Role::Button, "Save PNG…");
    plane2.dump("k2ge-plane2");
}

#[test]
fn k2ge_sprites_gallery() {
    // GOLDEN: `design-k2ge-sprites.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = k2ge_page(
        top_host_api::NgpChip::K2ge,
        false,
        top_ui::k2ge::Page::Sprites,
        |viewer| viewer.sprite = 1,
    );
    state.node(
        Role::Label,
        "64 sprite records · 5 shown · 5 on screen · 2 chains · global offset 4, 2",
    );
    state.node(
        Role::Label,
        "Sprite #1 · chain H from #0 (3 sprites) · tile $005 · pos (32,26) · raw (+8,24) · depth 3 · palette 1 · flip none",
    );
    state.node(Role::Button, "Save PNG…");
    state.dump("k2ge-sprites");
}

#[test]
fn k2ge_palettes_native_gallery() {
    // GOLDEN: `design-k2ge-palettes.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = k2ge_page(
        top_host_api::NgpChip::K2ge,
        false,
        top_ui::k2ge::Page::Palettes,
        |_| {},
    );
    state.node(Role::Label, "Palettes native colour");
    state.node(Role::Label, "Native colour palettes ($8200–$837F)");
    state.node(Role::Label, "Background ($83E0)");
    state.node(Role::Label, "Window ($83F0)");
    state.node(Role::Button, "Save PNG…");
    state.dump("k2ge-palettes");
}

#[test]
fn k2ge_palettes_compatible_gallery() {
    // GOLDEN: `design-k2ge-palettes-compat.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = k2ge_page(
        top_host_api::NgpChip::K2ge,
        true,
        top_ui::k2ge::Page::Palettes,
        |_| {},
    );
    state.node(Role::Label, "Palettes K1GE compatible");
    state.node(Role::Label, "K1GE compatibility palettes ($8380–$83DF)");
    state.node(Role::Label, "Sprites ($8380)");
    state.node(Role::Label, "Plane 1 ($83A0)");
    state.node(Role::Label, "Plane 2 ($83C0)");
    state.node(Role::Label, "Background ($83E0)");
    state.node(Role::Label, "Window ($83F0)");
    state.node(Role::Button, "Save PNG…");
    state.dump("k2ge-palettes-compat");
}

#[test]
fn k1ge_palettes_mono_gallery() {
    // GOLDEN: `design-k1ge-palettes.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = k2ge_page(
        top_host_api::NgpChip::K1ge,
        false,
        top_ui::k2ge::Page::Palettes,
        |_| {},
    );
    state.node(Role::Label, "K1GE graphics");
    state.node(Role::Label, "Monochrome 8-shade");
    state.node(Role::Label, "K1GE monochrome shades (0 white to 7 black)");
    state.node(Role::Label, "Shade LUTs ($8100–$8117)");
    state.node(Role::Button, "Save PNG…");
    state.dump("k1ge-palettes");
}

#[test]
fn neogeo_library_and_version_picker_gallery() {
    use top_ui::game_list::{CartridgeDetails, Game, GameId, GameList, NeoGeoEntry, System};

    let info = System::NeoGeo.info();
    assert_eq!(info.key, "snk.neogeo");
    assert_eq!(info.label, "SNK - Neo Geo");
    assert_eq!(info.mark, "NEO");

    let mut list = GameList::default();
    list.view.details_open = true;
    list.set_games([
        Game {
            id: GameId(300),
            title: "Synthetic Slug".into(),
            details: CartridgeDetails {
                file: Some("syn_slug.zip".into()),
                neogeo: Some(NeoGeoEntry {
                    set: "syn_slug".into(),
                    parent: None,
                    support: "Runnable".into(),
                    aes_only: false,
                }),
                ..Default::default()
            },
            sha1: None,
            system: Some("Neo Geo".into()),
            catalogue_system: System::NeoGeo,
            region: None,
            size_bytes: Some(4 * 1024 * 1024),
            date_added: None,
            favourite: false,
            last_played: None,
        },
        Game {
            id: GameId(301),
            title: "Synthetic Slug (Alt)".into(),
            details: CartridgeDetails {
                file: Some("syn_sluga.zip".into()),
                neogeo: Some(NeoGeoEntry {
                    set: "syn_sluga".into(),
                    parent: Some("syn_slug".into()),
                    support: "Listed only".into(),
                    aes_only: true,
                }),
                ..Default::default()
            },
            sha1: None,
            system: Some("Neo Geo".into()),
            catalogue_system: System::NeoGeo,
            region: None,
            size_bytes: Some(4 * 1024 * 1024),
            date_added: None,
            favourite: false,
            last_played: None,
        },
    ]);
    let mut gallery = gallery();
    gallery.page([], |ui| {
        list.show(ui);
    });
    let state = gallery.see().page([], |ui| {
        list.show(ui);
    });
    state.node(Role::Button, "SNK - Neo Geo, 2 games");
    state.node(Role::Label, "Runnable");
    state.dump("neogeo-library");
}

#[test]
fn neogeo_system_menu_gallery() {
    use top_ui::shell::NeoGeoBoardReading;

    const NEOGEO_BOARD: BoardReading<'_> = BoardReading {
        short: "MV-1",
        full: "Neo Geo MVS (MV-1, Europe).",
        source: BoardSource::Explicit,
        console: None,
        tape: None,
        pocket: false,
        neogeo: Some(NeoGeoBoardReading {
            is_mvs: true,
            has_card_slot: true,
        }),
    };
    let mut gallery = gallery();
    let coin = system_menu(
        &mut gallery,
        atari(&EMPTY, &NEOGEO_BOARD),
        "Neo Geo Coin 1",
        "neogeo-system-menu",
    );
    assert_eq!(coin.len(), 1, "one Coin 1 item on MVS");
    assert!(!coin[0].1, "Coin 1 is enabled while MVS runs");
    let mut mgr_gallery = self::gallery();
    let manager = system_menu(
        &mut mgr_gallery,
        atari(&EMPTY, &NEOGEO_BOARD),
        "Memory card & cabinet…",
        "neogeo-system-menu-manager",
    );
    assert_eq!(manager.len(), 1, "one Memory card & cabinet item");
}

/// The clock window with a date, a counter and a clock that holds no date. Each
/// button gives one action.
#[test]
fn clock_window_gallery() {
    use top_host_api::{
        DevicePath,
        clock::{CivilTime, ClockAct, ClockOrigin, ClockReading, ClockSource, ClockValue},
    };
    use top_ui::clock::{Action, ClockWindow};

    let path = DevicePath::CONSOLE;
    let date = CivilTime::new(1_709_209_496).unwrap();
    let reading = |source, away, value| ClockReading {
        path,
        origin: Some(ClockOrigin {
            source,
            away,
            notice: None,
        }),
        value,
    };
    let dated = reading(
        ClockSource::Host,
        Some(273_906),
        ClockValue::Date(Some(date)),
    );
    let counter = reading(ClockSource::Host, None, ClockValue::Counter(100_000));
    let broken = reading(ClockSource::Fixed, Some(0), ClockValue::Date(None));
    let hour = Action::Change(path, ClockAct::Advance(3600));
    for (name, clock, buttons) in [
        (
            "clock-date",
            dated,
            vec![
                ("Set to now", Action::SetToNow(path)),
                ("Set", Action::Change(path, ClockAct::Set(date))),
                ("Advance", hour),
            ],
        ),
        ("clock-counter", counter, vec![("Advance", hour)]),
        (
            "clock-no-date",
            broken,
            vec![("Set to now", Action::SetToNow(path)), ("Advance", hour)],
        ),
    ] {
        let mut window = ClockWindow::default();
        window.set_open(true);
        let mut gallery = gallery();
        gallery.page([], |ui| {
            window.show(ui.ctx(), &[clock]);
        });
        let state = gallery.see().page([], |ui| {
            window.show(ui.ctx(), &[clock]);
        });
        state.dump(name);
        for (label, expected) in buttons {
            let mut actions = Vec::new();
            let click = state.click(Role::Button, label);
            gallery.page([click], |ui| {
                actions.extend(window.show(ui.ctx(), &[clock]));
            });
            assert_eq!(actions, [expected], "{name}: {label}");
        }
    }
}

/// Every state of a memory card row, in the window over a game and in the Saves
/// tab.
#[test]
#[allow(clippy::too_many_lines)] // One fixture for every state of the rows.
fn memory_cards_gallery() {
    use top_ui::{
        game_list::{SidebarData, SidebarFacts, ViewMode},
        memory_cards::{Action, CardsWindow, Contents, File, FileAction, Pick, Slot},
    };

    let file = |title: &str, blocks| File {
        id: [blocks; 32],
        title: title.into(),
        blocks: blocks.into(),
    };
    let card = |label: &str, chosen, contents| Slot {
        label: label.into(),
        chosen,
        cards: vec![([1; 16], "Alpine Rally '94".into())],
        contents,
    };
    let slots = vec![
        card(
            "Memory card slot 1",
            Pick::Card([1; 16]),
            Contents::Files {
                files: vec![
                    file("ALPINE RALLY SEASON 1", 1),
                    file("A title that is much longer than the row it is in", 3),
                ],
                used: 4,
                free: 11,
            },
        ),
        card("Memory card slot 2", Pick::Shared, Contents::New),
    ];
    let mut others = slots.clone();
    others[0].chosen = Pick::Empty;
    others[0].contents = Contents::Empty;
    others[1].chosen = Pick::Card([2; 16]);
    others[1].contents =
        Contents::Refused("This card cannot be used. Its file has the wrong size.".into());

    let mut window = CardsWindow::default();
    window.set_open(true);
    for (name, slots) in [("memory-cards", &slots), ("memory-cards-refused", &others)] {
        let mut gallery = gallery();
        gallery.page([], |ui| {
            window.show(ui.ctx(), slots);
        });
        let state = gallery.see().page([], |ui| {
            window.show(ui.ctx(), slots);
        });
        state.node(Role::Label, "Memory card slot 1");
        state.node(Role::Button, "Import…");
        state.dump(name);
    }

    let mut gallery = gallery();
    gallery.shell.library.set_games(library());
    gallery.shell.library.view.mode = ViewMode::Grid;
    gallery.window = Some([2100, 1440]);
    let model = ShellModel::default();
    let title = library()[0].title.clone();
    let id = library()[0].id;
    let initial = gallery.frame(model, [], |_, _| {});
    gallery.frame(model, [initial.click(Role::Button, &title)], |_, _| {});
    let dock = gallery.settled(model);
    gallery.frame(model, [dock.click(Role::Tab, "Saves")], |_, _| {});
    gallery.shell.library.set_sidebar_facts(
        (id, SidebarData::Saves),
        std::sync::Arc::new(SidebarFacts {
            memory_cards: slots,
            ..SidebarFacts::default()
        }),
    );
    let saves = gallery.settled(model);
    saves.node(Role::Label, "Memory cards");
    saves.node(Role::Label, "Memory card slot 2");
    saves.dump("memory-cards-saves-tab");

    // A file is chosen, copied, moved and deleted. The last two ask.
    let line = "ALPINE RALLY SEASON 1 · 1";
    gallery.frame(model, [saves.click(Role::Button, line)], |_, _| {});
    let chosen = gallery.settled(model);
    chosen.dump("memory-cards-file");
    let sent = |change| {
        [ShellCommand::MemoryCard(
            Some(id),
            Action::File(0, [1; 32], change),
        )]
    };
    let copy = [chosen.click(Role::Button, "Copy")];
    let copied = gallery.frame(model, copy, |_, _| {});
    assert_eq!(copied.output.commands, sent(FileAction::Copy(Pick::Shared)));
    for (ask, confirm, change) in [
        ("Move…", "Move", FileAction::Move(Pick::Shared)),
        ("Delete…", "Delete", FileAction::Delete),
    ] {
        let shown = gallery.settled(model);
        let asked = gallery.frame(model, [shown.click(Role::Button, ask)], |_, _| {});
        assert!(asked.output.commands.is_empty());
        let question = gallery.settled(model);
        question.dump(&format!("memory-cards-{}", confirm.to_lowercase()));
        gallery.frame(model, [question.click(Role::Button, "Cancel")], |_, _| {});
        let shown = gallery.settled(model);
        gallery.frame(model, [shown.click(Role::Button, ask)], |_, _| {});
        let question = gallery.settled(model);
        let done = [question.click(Role::Button, confirm)];
        let done = gallery.frame(model, done, |_, _| {});
        assert_eq!(done.output.commands, sent(change));
    }

    // The memory of the console itself, which is erased after a question.
    let memory = |saved| top_ui::console_memory::Memory {
        label: "Console memory".into(),
        saved,
    };
    gallery.shell.library.set_sidebar_facts(
        (id, SidebarData::Saves),
        std::sync::Arc::new(SidebarFacts {
            console_memories: vec![memory(true), memory(false)],
            ..SidebarFacts::default()
        }),
    );
    let saves = gallery.settled(model);
    saves.dump("console-memory");
    gallery.frame(
        model,
        [saves.click(Role::Button, "Factory reset…")],
        |_, _| {},
    );
    let asked = gallery.settled(model);
    asked.dump("console-memory-question");
    gallery.frame(model, [asked.click(Role::Button, "Cancel")], |_, _| {});
    let saves = gallery.settled(model);
    let again = [saves.click(Role::Button, "Factory reset…")];
    gallery.frame(model, again, |_, _| {});
    let asked = gallery.settled(model);
    let erased = gallery.frame(model, [asked.click(Role::Button, "Erase")], |_, _| {});
    assert_eq!(erased.output.commands, [ShellCommand::ResetMemory(id, 0)]);
}

#[test]
fn neogeo_manager_gallery() {
    use top_ui::neogeo_manager::{CardEntry, ManagerModel, ManagerWindow};

    let mut manager = ManagerWindow::default();
    manager.open();
    let model = ManagerModel {
        board_name: "MV-1 (MVS)".into(),
        is_mvs: true,
        has_card_slot: true,
        card_inserted: true,
        card_write_protected: false,
        saves_detached: false,
        cabinet_id: Some("00000000000000000000000000000001".into()),
        cabinet_generation: 2,
        bios_change_notice: Some(
            "This cabinet was last used with a different BIOS. Choose how to proceed.".into(),
        ),
        status_note: None,
        cards: vec![CardEntry {
            id: [1; 16],
            label: "Card 1".into(),
            generation: 3,
            write_protected: false,
            active: true,
        }],
        active_slot: 0,
        slot_count: 1,
        led1: 0,
        led2: 0,
        marquee_lamp: None,
        saved_cabinets: Vec::new(),
        library_games: Vec::new(),
    };
    let mut gallery = gallery();
    gallery.page([], |ui| {
        manager.show(ui.ctx(), &model);
    });
    let state = gallery.see().page([], |ui| {
        manager.show(ui.ctx(), &model);
    });
    state.node(Role::Label, "Memory card (2 KiB JEIDA)");
    state.node(Role::Label, "Cabinet & backup RAM");
    state.dump("neogeo-manager");
}

#[test]
fn neogeo_music_tab_gallery() {
    use top_ui::game_list::{
        AudioTrack, CartridgeDetails, Game, GameId, GameList, NeoGeoEntry, Soundtrack, System,
    };

    let make_list = |soundtrack: Soundtrack| {
        let mut list = GameList::default();
        list.view.details_open = true;
        list.set_games([Game {
            id: GameId(400),
            title: "Synthetic Slug".into(),
            details: CartridgeDetails {
                file: Some("syn_slug.zip".into()),
                neogeo: Some(NeoGeoEntry {
                    set: "syn_slug".into(),
                    parent: None,
                    support: "Runnable".into(),
                    aes_only: false,
                }),
                ..Default::default()
            },
            sha1: None,
            system: Some("Neo Geo".into()),
            catalogue_system: System::NeoGeo,
            region: None,
            size_bytes: Some(4 * 1024 * 1024),
            date_added: None,
            favourite: false,
            last_played: None,
        }]);
        list.set_soundtrack(Some((GameId(400), soundtrack)));
        list
    };

    let mut probing_list = make_list(Soundtrack {
        message: Some("Probing sound commands…".into()),
        loading: true,
        seekable: false,
        source_label: Some("YM2610".into()),
        ..Soundtrack::default()
    });
    let mut probing_gallery = gallery();
    let initial = probing_gallery.see().page([], |ui| {
        probing_list.show(ui);
    });
    let probing = probing_gallery
        .see()
        .page([initial.click(Role::Tab, "Soundtrack")], |ui| {
            probing_list.show(ui);
        });
    probing.node(Role::Label, "Probing sound commands…");
    probing.dump("neogeo-music-probing");

    let mut list = make_list(Soundtrack {
        tracks: [
            AudioTrack {
                number: 1,
                sectors: 90 * 75,
            },
            AudioTrack {
                number: 2,
                sectors: 60 * 75,
            },
            AudioTrack {
                number: 3,
                sectors: 120 * 75,
            },
        ]
        .into(),
        track_names: [Some("Title Theme".into()), None, Some("Stage 1".into())].into(),
        track_subtitles: std::sync::Arc::default(),
        track_codes: [Some(0x02), Some(0x05), Some(0x08)].into(),
        source_label: Some("YM2610".into()),
        selected: 0,
        position: 18 * 75,
        playing: true,
        repeat: true,
        volume: 85,
        message: None,
        loading: false,
        seekable: true,
        shuffle: true,
        paused: false,
    });
    let mut gallery = gallery();
    let first = gallery.see().page([], |ui| {
        list.show(ui);
    });
    let state = gallery
        .see()
        .page([first.click(Role::Tab, "Soundtrack")], |ui| {
            list.show(ui);
        });
    state.node(Role::Label, "YM2610");
    state.node(Role::Label, "3 tracks · 4:30");
    state.node(Role::Button, "01. Title Theme, now playing, 1:12 left");
    state.node(Role::Button, "02. Track 02 ($05), 1:00");
    state.node(Role::Button, "03. Stage 1, 2:00");
    state.node(Role::Button, "Pause track");
    state.dump("neogeo-music-tab");
}

#[test]
fn ngcd_universe_card_prep_button_emits_edit_and_respects_busy_and_running_states() {
    use top_ui::settings::NgcdCardPrepPage;

    fn draw(
        gallery: &mut Gallery,
        window: &mut SettingsWindow,
        model: &SettingsModel<'_>,
        events: Vec<UiEvent>,
    ) -> State {
        gallery.page(events, |ui| {
            let opener = ui.button("Open");
            if !window.is_open() {
                window.open_game(&opener, "ngcd-player".into(), "Neo Geo CD".into());
            }
            window.show(ui, model);
        })
    }

    let options = GalleryOptions(Vec::new(), Vec::new());
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let make_model = |ngcd_card_prep| SettingsModel {
        options: &options,
        running_options: None,
        systems: &[top_ui::game_list::System::NeoGeoCd],
        game_system: Some(top_ui::game_list::System::NeoGeoCd),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        cartridge: None,
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep,
        achievements: None,
        libretro: None,
        audience: top_ui::shell::Audience::default(),
    };

    let mut gallery = gallery();
    let mut window = SettingsWindow::default();
    let ready = make_model(Some(NgcdCardPrepPage {
        busy: false,
        blocked_by_running_game: false,
    }));
    draw(&mut gallery, &mut window, &ready, vec![]);
    let state = draw(&mut gallery, &mut window, &ready, vec![]);
    let (_, button) = state
        .find(Role::Button, "Prepare card for Universe BIOS on CDZ")
        .expect("prep button shown when blank card is eligible");
    assert!(!button.is_disabled());
    draw(
        &mut gallery,
        &mut window,
        &ready,
        vec![state.click(Role::Button, "Prepare card for Universe BIOS on CDZ")],
    );
    assert_eq!(
        window.take_edits(),
        vec![SettingsEdit::PrepareNgcdUniverseCard]
    );

    let busy = make_model(Some(NgcdCardPrepPage {
        busy: true,
        blocked_by_running_game: false,
    }));
    let state = draw(&mut gallery, &mut window, &busy, vec![]);
    let (_, button) = state
        .find(Role::Button, "Prepare card for Universe BIOS on CDZ")
        .expect("prep button shown while busy");
    assert!(button.is_disabled());

    let blocked = make_model(Some(NgcdCardPrepPage {
        busy: false,
        blocked_by_running_game: true,
    }));
    let state = draw(&mut gallery, &mut window, &blocked, vec![]);
    let (_, button) = state
        .find(Role::Button, "Prepare card for Universe BIOS on CDZ")
        .expect("prep button shown while blocked by running game");
    assert!(button.is_disabled());

    let hidden = make_model(None);
    let state = draw(&mut gallery, &mut window, &hidden, vec![]);
    assert!(
        state
            .find(Role::Button, "Prepare card for Universe BIOS on CDZ")
            .is_none()
    );
}

#[test]
fn audio_latency_page_renders_fallback_and_emits_target_edit() {
    use top_ui::settings::{AudioBufferFallback, AudioLatencyPage};

    fn draw(
        gallery: &mut Gallery,
        window: &mut SettingsWindow,
        model: &SettingsModel<'_>,
        events: Vec<UiEvent>,
    ) -> State {
        gallery.page(events, |ui| {
            let opener = ui.button("Open");
            if !window.is_open() {
                window.open_global(&opener);
            }
            window.show(ui, model);
        })
    }

    let options = GalleryOptions(Vec::new(), Vec::new());
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let model = SettingsModel {
        options: &options,
        running_options: None,
        systems: &[top_ui::game_list::System::MegaDrive],
        game_system: None,
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        cartridge: None,
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: Some(AudioLatencyPage {
            requested_ms: 30,
            effective_ms: Some(60),
            fallback: Some(AudioBufferFallback::DeviceBufferTooLarge),
        }),
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
        audience: top_ui::shell::Audience::default(),
    };

    let mut gallery = gallery();
    let mut window = SettingsWindow::default();
    // Audio is the only emulator-wide page in this model, so open_global lands on it.
    draw(&mut gallery, &mut window, &model, vec![]);
    let state = draw(&mut gallery, &mut window, &model, vec![]);
    assert!(state.find(Role::Label, "Buffer target").is_some());
    assert!(state.find(Role::Label, "Active target: 60 ms").is_some());
    assert!(
        state
            .find(Role::Label, "The audio device needs a larger buffer.")
            .is_some()
    );
    let (combo_id, _) = state
        .find(Role::ComboBox, "30 ms")
        .expect("buffer target combo box");
    draw(
        &mut gallery,
        &mut window,
        &model,
        vec![UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: combo_id,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    let menu = draw(&mut gallery, &mut window, &model, vec![]);
    draw(
        &mut gallery,
        &mut window,
        &model,
        vec![menu.click(Role::Button, "40 ms")],
    );
    assert_eq!(
        window.take_edits(),
        vec![SettingsEdit::AudioBufferTarget(40)]
    );
}

#[test]
fn the_game_boy_rows_are_distinct_library_systems_with_sgb_badge() {
    use top_ui::game_list::System;

    let dmg = System::GameBoy.info();
    let gbc = System::GameBoyColor.info();
    assert_eq!(dmg.label, "Nintendo - Game Boy");
    assert_eq!(gbc.label, "Nintendo - Game Boy Color");
    assert_eq!(dmg.mark, "GB");
    assert_eq!(gbc.mark, "GBC");
    assert_ne!(dmg.key, gbc.key);
    assert_ne!(dmg.mark, gbc.mark);
    for system in [System::GameBoy, System::GameBoyColor] {
        assert_eq!(System::from_key(system.info().key), Some(system));
        assert!(System::ROWS.contains(&system));
    }

    let mut gallery = gallery();
    gallery.window = Some([1920, 1080]);
    let mut games = library();
    games.push(Game {
        id: GameId(210),
        title: "Synthetic DMG Enhanced".into(),
        details: CartridgeDetails {
            sgb_enhanced: true,
            header_name: Some("SYNTHETIC DMG".into()),
            file: Some("Synthetic DMG Enhanced.gb".into()),
            ..Default::default()
        },
        sha1: None,
        system: Some("GB".into()),
        catalogue_system: System::GameBoy,
        region: None,
        size_bytes: Some(256 * 1024),
        date_added: None,
        favourite: false,
        last_played: None,
    });
    games.push(Game {
        id: GameId(211),
        title: "Synthetic Color Dual".into(),
        details: CartridgeDetails {
            header_name: Some("SYNTHETIC GBC".into()),
            file: Some("Synthetic Color Dual.gbc".into()),
            ..Default::default()
        },
        sha1: None,
        system: Some("GBC".into()),
        catalogue_system: System::GameBoyColor,
        region: None,
        size_bytes: Some(1024 * 1024),
        date_added: None,
        favourite: false,
        last_played: None,
    });
    gallery.shell.library.set_games(games);
    let list = gallery.settled(ShellModel::default());
    list.node(Role::Button, "Nintendo - Game Boy, 1 game");
    list.node(Role::Button, "Nintendo - Game Boy Color, 1 game");
    let (_, sgb_row) = list.node(Role::Button, "Synthetic DMG Enhanced");
    assert!(
        sgb_row
            .description()
            .is_some_and(|text| text.contains("Super Game Boy enhanced.")),
        "SGB Enhanced rows expose the badge to screen readers"
    );
    list.dump("game-boy-library");
}

/// The Game Boy and Game Boy Color BIOS, settings, controls and refusal screens.
#[test]
#[allow(clippy::too_many_lines)] // One fixture per screen.
fn the_game_boy_bios_settings_controls_and_refusal_screens() {
    use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
    use top_ui::settings::{
        AlternativeBoot, BindingRow, BiosPage, BiosRow, ControlsPage, DeviceCatalog, PortBindings,
    };

    let val = |key: &str, label: &str| OptionValue {
        key: key.into(),
        label: label.into(),
    };
    let options = GalleryOptions(
        vec![
            OptionCategory {
                key: "general".into(),
                label: "General".into(),
                description: String::new(),
            },
            OptionCategory {
                key: "video".into(),
                label: "Video".into(),
                description: String::new(),
            },
        ],
        vec![
            OptionDef {
                key: "gb.model".into(),
                label: "Hardware model".into(),
                description: "Choose which Game Boy console runs the game.".into(),
                category: Some("general".into()),
                values: vec![
                    val("auto", "Auto"),
                    val("dmg", "Game Boy (DMG-B)"),
                    val("cgb", "Game Boy Color (CGB-E)"),
                ],
                default: "auto".into(),
                takes_effect_on_load: true,
                enhancement: Some(EnhancementClass::Configuration),
            },
            OptionDef {
                key: "gb.prefer_cgb".into(),
                label: "Prefer Game Boy Color".into(),
                description: "Run monochrome games on Game Boy Color when Hardware model is Auto."
                    .into(),
                category: Some("general".into()),
                values: vec![val("off", "Off"), val("on", "On")],
                default: "off".into(),
                takes_effect_on_load: true,
                enhancement: Some(EnhancementClass::Configuration),
            },
            OptionDef {
                key: "gb.palette".into(),
                label: "DMG palette".into(),
                description: "Colour palette used for monochrome Game Boy shade output.".into(),
                category: Some("video".into()),
                values: vec![
                    val("auto", "Auto (by console)"),
                    val("green", "Classic DMG green"),
                    val("pocket", "Pocket grey"),
                    val("custom", "User palette"),
                ],
                default: "auto".into(),
                takes_effect_on_load: false,
                enhancement: Some(EnhancementClass::FinalPresentation),
            },
            OptionDef {
                key: "gb.lcd.correction".into(),
                label: "LCD colour correction".into(),
                description: "Integer colour matrix matching reflective LCD panels.".into(),
                category: Some("video".into()),
                values: vec![
                    val("off", "Off"),
                    val("cgb", "Game Boy Color"),
                    val("agb", "Game Boy Advance"),
                ],
                default: "off".into(),
                takes_effect_on_load: false,
                enhancement: Some(EnhancementClass::FinalPresentation),
            },
            OptionDef {
                key: "gb.lcd.blend".into(),
                label: "Frame blending".into(),
                description: "Integer fixed-point LCD frame blending.".into(),
                category: Some("video".into()),
                values: vec![val("off", "Off"), val("half", "50%")],
                default: "off".into(),
                takes_effect_on_load: false,
                enhancement: Some(EnhancementClass::FinalPresentation),
            },
        ],
    );
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let bios = BiosPage {
        images: vec![],
        scan: None,
        folder: "/home/player/TopEmu/BIOS".into(),
        folder_overridden: false,
        note: Some(
            "Official boot ROMs are optional. Without one, TopEmu plays with the open boot ROM."
                .into(),
        ),
        rows: vec![
            BiosRow {
                key: "gb-dmg",
                label: "Game Boy (DMG) boot ROM",
                status: "Open boot ROM · Official dump optional".into(),
                detail: "256-byte DMG-B boot ROM, matched by SHA-1.".into(),
                overridden: false,
                warning: false,
                alternative_boot: None,
                candidates: Vec::new(),
            },
            BiosRow {
                key: "gb-cgb",
                label: "Game Boy Color (CGB) boot ROM",
                status: "cgb_boot.bin is 2,048 bytes (packed dump without the $0100\u{2013}$01FF cartridge header gap). TopEmu expects the 2,304-byte layout."
                    .into(),
                detail: "2,304-byte CGB-E boot ROM, matched by SHA-1.".into(),
                overridden: true,
                warning: true,
                alternative_boot: Some(AlternativeBoot::OpenGbBoot),
                candidates: Vec::new(),
            },
        ],
    };
    let action = |name: &str, key: &str, controller: &str| BindingRow {
        action: name.into(),
        keyboard: Some(key.into()),
        controller: Some(controller.into()),
        ..BindingRow::default()
    };
    let controls = ControlsPage {
        catalog: DeviceCatalog::default(),
        options: vec![],
        players: vec![],
        conflict: None,
        vibration: vec![],
        keys: vec![],
        ports: vec![PortBindings {
            title: "Game Boy pad".into(),
            device: None,
            rows: vec![
                action("Up", "Up", "Controller 1 D-pad up"),
                action("Down", "Down", "Controller 1 D-pad down"),
                action("Left", "Left", "Controller 1 D-pad left"),
                action("Right", "Right", "Controller 1 D-pad right"),
                action("B", "A", "Controller 1 South"),
                action("A", "S", "Controller 1 East"),
                action("Select", "Backspace", "Controller 1 Back"),
                action("Start", "Return", "Controller 1 Start"),
            ],
        }],
    };
    let mut gallery = gallery();
    let model = SettingsModel {
        options: &options,
        running_options: None,
        systems: &[
            top_ui::game_list::System::GameBoy,
            top_ui::game_list::System::GameBoyColor,
        ],
        game_system: Some(top_ui::game_list::System::GameBoyColor),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Player,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        cartridge: None,
        folders: None,
        library: None,
        bios: Some(&bios),
        controls: Some(&controls),
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    for (scene, open) in [
        ("game-boy-bios", 0),
        ("game-boy-controls", 1),
        ("game-boy-game", 2),
    ] {
        let mut window = SettingsWindow::default();
        let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
            gallery.see().page(events, |ui| {
                let opener = ui.button("Open");
                if !window.is_open() {
                    match open {
                        0 => window.open_bios_for(&opener, top_ui::game_list::System::GameBoyColor),
                        1 => window.open_controls_for(&opener, top_ui::game_list::System::GameBoy),
                        _ => window.open_game(&opener, "gb".into(), "Synthetic Color Dual".into()),
                    }
                }
                window.show(ui, &model);
            })
        };
        draw(&mut gallery, vec![]);
        let state = draw(&mut gallery, vec![]);
        if open == 0 {
            assert!(
                state.tree.nodes.iter().any(|(_, node)| {
                    node.label() == Some("Game Boy Color (CGB) boot ROM")
                        || node.value() == Some("Game Boy Color (CGB) boot ROM")
                }),
                "{scene}"
            );
            state.node(
                Role::Button,
                "Use open boot ROM for Game Boy Color (CGB) boot ROM",
            );
        }
        if open == 1 {
            for action in ["Up", "Down", "Left", "Right", "B", "A", "Select", "Start"] {
                let name = format!("{action} on game boy pad");
                assert!(
                    state
                        .tree
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some(name.as_str())),
                    "{name} is a row of the Game Boy pad"
                );
            }
        }
        state.dump(scene);
    }

    // A refusal when the user explicitly required an official boot ROM that is not installed.
    let lines = vec![
        "This game is set to require the official Game Boy Color (CGB-E) boot ROM, which was not \
         found. Add the 2,304-byte dump in Settings \u{2192} BIOS, or switch Boot ROM back to \
         Auto to play with the open boot ROM."
            .to_owned(),
    ];
    let message = Message {
        title: "\u{201c}Synthetic Color Dual\u{201d} did not start",
        lines: &lines,
        detail: Some("Game Boy Color (CGB-E) boot ROM Missing"),
        action: Some("Open BIOS settings\u{2026}"),
        secondary: None,
        dismiss: None,
    };
    let running_model = running(&EMPTY);
    for _ in 0..2 {
        gallery.frame(running_model, [], |ui, _| {
            let _ = ask(ui, &message);
        });
    }
    let shown = gallery.see().frame(running_model, [], |ui, _| {
        let _ = ask(ui, &message);
    });
    shown.node(Role::Dialog, message.title);
    shown.dump("game-boy-bios-refusal");
}

#[test]
fn tdo_library_and_profile_saves_gallery() {
    use top_host_api::{TdoNvramBlock, TdoNvramFile, TdoNvramStatus, TdoNvramView};
    use top_ui::game_list::{CartridgeDetails, Game, GameId, GameList, System};
    use top_ui::tdo_nvram::{self, Model};

    let mut list = GameList::default();
    list.set_games([Game {
        id: GameId(796),
        title: "Synthetic Opera Volume".into(),
        details: CartridgeDetails::default(),
        sha1: Some([0x79; 20]),
        system: Some("3DO".into()),
        catalogue_system: System::Tdo,
        region: None,
        size_bytes: Some(32_768),
        date_added: None,
        favourite: false,
        last_played: None,
    }]);
    let media = list.media_game(GameId(796)).unwrap();
    assert_eq!(media.system, "tdo");
    assert_eq!(media.sha1, [0x79; 20]);
    let mut gallery = gallery();
    gallery.page([], |ui| {
        list.show(ui);
    });
    let library = gallery.see().page([], |ui| {
        list.show(ui);
    });
    library.node(Role::Button, "3DO, 1 game");
    library.dump("3do-library");

    let mut open = true;
    let mut confirm = None;
    let mut draw = |ui: &mut egui::Ui| {
        let _ = tdo_nvram::draw(
            ui,
            Model {
                path: std::path::Path::new("tdo-fz1-usa.nvram"),
                image: Some(TdoNvramView {
                    status: TdoNvramStatus::Valid,
                    label: "nvram".into(),
                    free_bytes: Some(32_512),
                    used_bytes: Some(256),
                    anchor: None,
                    free: Vec::new(),
                    files: vec![TdoNvramFile {
                        block: TdoNvramBlock {
                            offset: 152,
                            bytes: 104,
                            next: 256,
                            previous: 132,
                        },
                        name: "Synthetic Save".into(),
                        byte_len: 40,
                        data_offset: 216,
                    }],
                }),
                error: None,
                in_use: true,
            },
            &mut open,
            &mut confirm,
        );
    };
    gallery.page([], &mut draw);
    let saves = gallery.see().page([], &mut draw);
    saves.node(Role::Button, "Export save");
    assert!(saves.node(Role::Button, "Delete save").1.is_disabled());
    saves.dump("3do-nvram-manager");
}

#[test]
fn tdo_missing_kanji_firmware_gallery() {
    let mut gallery = gallery();
    let lines = [top_i18n::t!(
        "tdo-firmware-required",
        role = "3DO Kanji ROM2",
        model = "Panasonic FZ-1J (Japan)"
    )];
    let message = Message {
        title: "Synthetic Opera Volume did not start",
        lines: &lines,
        detail: Some("Panasonic FZ-1J (Japan) · Kanji ROM2"),
        action: Some("Open BIOS settings"),
        secondary: None,
        dismiss: None,
    };
    gallery.page([], |ui| {
        let _ = ask(ui, &message);
    });
    let state = gallery.see().page([], |ui| {
        let _ = ask(ui, &message);
    });
    state.node(Role::Dialog, message.title);
    state.node(Role::Button, "Open BIOS settings");
    state.dump("3do-firmware-refusal");
}

fn pad_press(action: top_ui::PadAction) -> UiEvent {
    UiEvent::PadAction(top_ui::PadActionEvent {
        device: top_ui::PadDeviceId(0),
        glyphs: top_ui::PadGlyphSet::Xbox,
        action,
        repeat: false,
        pressed: true,
    })
}

#[test]
fn the_keypad_is_in_the_game_menu_of_an_atari_5200_game_only() {
    let mut gallery = gallery();
    let mut model = running(&EMPTY);
    model.status.keypad = true;
    let keypad = system_menu(&mut gallery, model, "Keypad", "a5200-system-menu");
    assert_eq!(keypad.len(), 1);
    let mut other_gallery = self::gallery();
    let other = system_menu(
        &mut other_gallery,
        running(&EMPTY),
        "Keypad",
        "a5200-other-system-menu",
    );
    assert!(other.is_empty());
}

/// The Atari 5200 keypad window with a game's own key names.
#[test]
fn the_keypad_shows_the_games_key_names_and_sends_a_key() {
    use top_host_api::{DevicePath, KeySet, a5200::Key as PadKey};
    use top_ui::keypad::{Keypad, KeypadAction, KeypadModel};

    let mut gallery = gallery();
    let mut keypad = Keypad::default();
    keypad.open(false);
    let model = KeypadModel {
        devices: &[
            (DevicePath::port(0), &top_session::A5200_KEYPAD),
            (DevicePath::port(1), &top_session::A5200_KEYPAD),
        ],
        labels: Some("*=Level|0=Joystick/Keypad|#=1-2 Players"),
        key_names: &[],
        picture: None,
        picture_problem: None,
        card_area: None,
        calibrate: true,
        attached: None,
        typing: None,
    };
    let mut actions = Vec::new();
    gallery.page([], |ui| actions.extend(keypad.show(ui.ctx(), &model)));
    let shown = gallery
        .see()
        .page([], |ui| actions.extend(keypad.show(ui.ctx(), &model)));
    shown.dump("a5200-keypad");
    assert!(actions.is_empty());
    for name in ["Start", "Pause", "Reset", "5", "#: 1-2 Players"] {
        shown.node(Role::Button, name);
    }
    let click = shown.click(Role::Button, "#: 1-2 Players");
    gallery.page([click], |ui| {
        actions.extend(keypad.show(ui.ctx(), &model));
    });
    assert_eq!(
        actions,
        [
            KeypadAction::Keys {
                path: DevicePath::port(0),
                keys: KeySet::EMPTY.with(PadKey::Hash as u8)
            },
            KeypadAction::Keys {
                path: DevicePath::port(0),
                keys: KeySet::EMPTY
            },
        ]
    );
    assert!(keypad.is_open(), "a pointer leaves the keypad open");
}

#[test]
fn a_controller_presses_one_key_and_closes_the_keypad() {
    use top_host_api::{DevicePath, KeySet, a5200::Key as PadKey};
    use top_ui::PadAction;
    use top_ui::keypad::{Keypad, KeypadAction, KeypadModel};

    let mut gallery = gallery();
    let mut keypad = Keypad::default();
    keypad.open(true);
    let model = KeypadModel {
        devices: &[(DevicePath::port(0), &top_session::A5200_KEYPAD)],
        labels: None,
        key_names: &[],
        picture: None,
        picture_problem: None,
        card_area: None,
        calibrate: true,
        attached: None,
        typing: None,
    };
    let mut actions = Vec::new();
    gallery.page([], |ui| actions.extend(keypad.show(ui.ctx(), &model)));
    let shown = gallery
        .see()
        .page([], |ui| actions.extend(keypad.show(ui.ctx(), &model)));
    shown.dump("a5200-keypad-controller");
    for press in [PadAction::Down, PadAction::Right, PadAction::Confirm] {
        gallery.page([pad_press(press)], |ui| {
            actions.extend(keypad.show(ui.ctx(), &model));
        });
    }
    assert_eq!(
        actions,
        [
            KeypadAction::Keys {
                path: DevicePath::port(0),
                keys: KeySet::EMPTY.with(PadKey::Two as u8)
            },
            KeypadAction::Keys {
                path: DevicePath::port(0),
                keys: KeySet::EMPTY
            },
            KeypadAction::Close,
        ]
    );
    assert!(!keypad.is_open());
}

/// The window of the player's sheets: an empty slot asks for a file, one with
/// a file can be hidden and removed, and Escape closes the window.
#[test]
fn the_screen_overlay_window_asks_for_a_file_and_changes_a_sheet() {
    use top_ui::screen_overlay::{
        Overlays, ScreenOverlay, ScreenOverlayAction, ScreenOverlayModel,
    };

    let mut gallery = gallery();
    let mut window = ScreenOverlay::default();
    let mut overlays = Overlays::default();
    window.toggle(&overlays);
    let mut act = |overlays: &Overlays, name: &str, event: Option<(Role, &str)>| {
        let model = ScreenOverlayModel {
            overlays,
            unreadable: false,
        };
        let mut action = None;
        gallery.page([], |ui| action = window.show(ui.ctx(), &model));
        let shown = gallery
            .see()
            .page([], |ui| action = window.show(ui.ctx(), &model));
        shown.dump(name);
        assert_eq!(action, None, "{name}");
        let events = match event {
            Some((role, name)) => vec![shown.click(role, name)],
            None => press(Key::Escape).to_vec(),
        };
        gallery.page(events, |ui| action = window.show(ui.ctx(), &model));
        (action, window.is_open())
    };
    let empty = act(
        &overlays,
        "screen-overlay-empty",
        Some((Role::Button, "Choose image…")),
    );
    assert_eq!(empty, (Some(ScreenOverlayAction::Choose(0)), true));

    overlays.choose(1, "/sheets/Tennis.png".into());
    let hidden = Overlays {
        shown: None,
        ..overlays.clone()
    };
    for (name, expected) in [("Show", hidden), ("Remove", Overlays::default())] {
        let role = if name == "Show" {
            Role::CheckBox
        } else {
            Role::Button
        };
        let (action, open) = act(&overlays, "screen-overlay-sheet", Some((role, name)));
        assert_eq!(
            action,
            Some(ScreenOverlayAction::Change {
                overlays: Box::new(expected),
                settled: true
            })
        );
        assert!(open);
    }
    assert_eq!(act(&overlays, "screen-overlay-sheet", None), (None, false));
}

#[test]
fn joystick_calibration_saves_only_a_full_circle() {
    use top_ui::calibration::{Calibration, CalibrationAction, CalibrationModel, Travel};

    let mut gallery = gallery();
    let mut calibration = Calibration::default();
    let at = |position| CalibrationModel {
        title: "Calibrate joystick, port 1",
        position,
        least_travel: 8_000,
    };
    let mut done = None;
    gallery.page([], |ui| done = calibration.show(ui, at([0, 0])));
    let rest = gallery
        .see()
        .page([], |ui| done = calibration.show(ui, at([0, 0])));
    rest.dump("a5200-calibration-rest");
    let next = rest.click(Role::Button, "Next");
    gallery.page([next], |ui| done = calibration.show(ui, at([0, 0])));
    for position in [[30_000, 30_000], [-30_000, -30_000]] {
        gallery.page([], |ui| done = calibration.show(ui, at(position)));
    }
    let circle = gallery
        .see()
        .page([], |ui| done = calibration.show(ui, at([0, 0])));
    circle.dump("a5200-calibration-circle");
    assert_eq!(done, None);
    let save = circle.click(Role::Button, "Save");
    gallery.page([save], |ui| done = calibration.show(ui, at([0, 0])));
    assert_eq!(
        done,
        Some(CalibrationAction::Save(Travel {
            centre: [0, 0],
            min: [-30_000, -30_000],
            max: [30_000, 30_000],
        }))
    );
}

/// The adjustments of a knob that a stick drives.
#[test]
fn the_adjust_dialog_shows_the_place_and_reports_a_choice() {
    use top_ui::adjust::{Adjust, AdjustAction, AdjustModel};

    let mut gallery = gallery();
    let mut dialog = Adjust::default();
    let model = AdjustModel {
        name: "Speed on console",
        place: Some(0.4),
        one_way: false,
        moving: false,
        sensitivity: 100,
        dead_zone: Some(15),
        turn: Some(false),
        center: true,
        calibrate: true,
    };
    let mut actions = Vec::new();
    gallery.page([], |ui| actions.extend(dialog.show(ui, &model)));
    let shown = gallery
        .see()
        .page([], |ui| actions.extend(dialog.show(ui, &model)));
    shown.dump("adjust-knob");
    assert_eq!(actions, []);
    for (role, name, action) in [
        (
            Role::RadioButton,
            "Turn while held",
            AdjustAction::Turn(true),
        ),
        (Role::Button, "Reverse", AdjustAction::Reverse),
        (Role::Button, "Center", AdjustAction::Center),
        (Role::Button, "Done", AdjustAction::Done),
    ] {
        let click = shown.click(role, name);
        gallery.page([click], |ui| actions.extend(dialog.show(ui, &model)));
        gallery.page([], |ui| actions.extend(dialog.show(ui, &model)));
        assert_eq!(std::mem::take(&mut actions), [action], "{name}");
    }
}

/// The switches and knobs of a console, for the mouse and for a controller.
#[test]
fn the_console_panel_moves_a_knob_and_a_switch() {
    use top_host_api::DevicePath;
    use top_ui::{
        PadAction,
        console_panel::{ConsoleAction, ConsoleLevel, ConsolePanel, ConsoleRow},
    };

    let row = |control, name: &str, level, value| ConsoleRow {
        path: DevicePath::CONSOLE,
        control,
        name: name.into(),
        level,
        value,
        sources: String::new(),
    };
    let knob = ConsoleLevel::Knob { low: 0, high: 100 };
    let rows = [
        row("speed", "Speed", knob, 20),
        row("expert", "Expert", ConsoleLevel::Switch, 0),
    ];
    let set = |control, value| ConsoleAction::Set {
        path: DevicePath::CONSOLE,
        control,
        value,
    };
    let mut gallery = gallery();
    let mut panel = ConsolePanel::default();
    panel.open(true);
    let mut actions = Vec::new();
    gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), &rows, false)));
    let shown = gallery
        .see()
        .page([], |ui| actions.extend(panel.show(ui.ctx(), &rows, false)));
    shown.dump("console-panel");
    for press in [
        PadAction::Right,
        PadAction::Confirm,
        PadAction::Down,
        PadAction::Confirm,
    ] {
        gallery.page([pad_press(press)], |ui| {
            actions.extend(panel.show(ui.ctx(), &rows, false));
        });
    }
    assert_eq!(
        std::mem::take(&mut actions),
        [set("speed", 25), set("speed", 50), set("expert", 1)]
    );
    // A movie sets the controls.
    gallery.page([pad_press(PadAction::Confirm)], |ui| {
        actions.extend(panel.show(ui.ctx(), &rows, true));
    });
    assert_eq!(actions, []);
    // The movie's line made the window wider and taller. It keeps the width,
    // and its height takes a pass to come back, so the switch has moved.
    gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), &rows, false)));
    let settled = gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), &rows, false)));
    // A real press: an accessibility click presses no pointer.
    let at = settled.node(Role::CheckBox, "Expert").1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let pos = [
        f64::midpoint(at.x0, at.x1) as f32 * SCALE,
        f64::midpoint(at.y0, at.y1) as f32 * SCALE,
    ];
    let button = |pressed| UiEvent::PointerButton {
        pos,
        button: top_ui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    gallery.page([UiEvent::PointerMoved(pos), button(true)], |ui| {
        actions.extend(panel.show(ui.ctx(), &rows, false));
    });
    gallery.page([button(false)], |ui| {
        actions.extend(panel.show(ui.ctx(), &rows, false));
    });
    gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), &rows, false)));
    assert_eq!(std::mem::take(&mut actions), [set("expert", 1)]);
    assert!(!panel.takes_pad(), "the pointer gives the controllers back");
    gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), &[], false)));
    assert_eq!(actions, [ConsoleAction::Close]);
    assert!(!panel.is_open());
}

/// The buttons on a console's case, with what presses each on the host.
#[test]
fn the_console_panel_presses_a_button() {
    use top_host_api::DevicePath;
    use top_ui::{
        PadAction,
        console_panel::{ConsoleAction, ConsoleLevel, ConsolePanel, ConsoleRow},
    };

    let rows = [
        ("time", "Time (1)", "A, Controller 1 West"),
        ("mode", "Mode (2)", "W, Controller 1 North"),
        ("hold", "Hold (3)", "R, Controller 1 Back"),
        ("start", "Start (4)", "Enter, Controller 1 Start"),
        ("reset", "Reset", ""),
    ]
    .map(|(control, name, sources)| ConsoleRow {
        path: DevicePath::CONSOLE,
        control,
        name: name.into(),
        level: ConsoleLevel::Button,
        value: 0,
        sources: sources.into(),
    });
    let press = |control| ConsoleAction::Set {
        path: DevicePath::CONSOLE,
        control,
        value: 1,
    };
    let mut gallery = gallery();
    let mut panel = ConsolePanel::default();
    panel.open(true);
    let mut actions = Vec::new();
    gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), &rows, false)));
    let shown = gallery
        .see()
        .page([], |ui| actions.extend(panel.show(ui.ctx(), &rows, false)));
    shown.dump("console-panel-buttons");
    shown.node(Role::Label, "Enter, Controller 1 Start");
    // Left and right have nothing to change. The second press counts too,
    // although the machine has not moved in between.
    for button in [
        PadAction::Right,
        PadAction::Confirm,
        PadAction::Confirm,
        PadAction::Down,
        PadAction::Confirm,
    ] {
        gallery.page([pad_press(button)], |ui| {
            actions.extend(panel.show(ui.ctx(), &rows, false));
        });
    }
    assert_eq!(
        std::mem::take(&mut actions),
        [press("time"), press("time"), press("mode")]
    );
    for (control, name) in [("start", "Start (4)"), ("reset", "Reset")] {
        gallery.page([shown.click(Role::Button, name)], |ui| {
            actions.extend(panel.show(ui.ctx(), &rows, false));
        });
        assert_eq!(std::mem::take(&mut actions), [press(control)]);
    }
    // A movie sets the controls.
    gallery.page([shown.click(Role::Button, "Reset")], |ui| {
        actions.extend(panel.show(ui.ctx(), &rows, true));
    });
    assert_eq!(actions, []);
}

/// The status bar says which buttons start a game, also in the Player view,
/// and opens the window that presses them.
#[test]
fn the_status_bar_names_the_console_buttons_that_start_a_game() {
    let buttons = "Time (1): A · Mode (2): W · Hold (3): R · Start (4): Enter";
    let mut model = running(&EMPTY);
    model.audience = top_ui::shell::Audience::Player;
    model.status.console_panel = true;
    model.status.start_buttons = Some(buttons);
    let mut gallery = gallery();
    gallery.frame(model, [], |_, _| {});
    let shown = gallery.see().frame(model, [], |_, _| {});
    shown.dump("status-start-buttons");
    let chip = format!("Console buttons: {buttons}");
    let clicked = gallery.frame(model, [shown.click(Role::Button, &chip)], |_, _| {});
    let commands = &clicked.output.commands;
    assert!(commands.contains(&ShellCommand::ToggleConsolePanel));
    model.status.start_buttons = None;
    gallery.frame(model, [], |_, _| {});
    let quiet = gallery.frame(model, [], |_, _| {});
    assert!(quiet.find(Role::Button, &chip).is_none());
}

/// The chip points to the same panel as the quick menu, even if a player
/// removed every binding. A replay already supplies its own keys.
#[test]
fn start_keys_open_the_keyboard_or_keypad_from_the_status_bar() {
    use top_session::{coleco, intv, odyssey2};
    use top_ui::shell::{MovieMode, MovieReading, StartKeys};

    for (device, bindings, label, scene) in [
        (
            &odyssey2::KEYBOARD,
            "0–9",
            "Start keys · 0–9 · Console keyboard",
            "status-start-keyboard",
        ),
        (
            &coleco::HAND_KEYS,
            "1–8, Keypad 1–8",
            "Start keys · 1–8, Keypad 1–8 · Keypad",
            "status-start-keypad",
        ),
        (
            &intv::KEYS,
            "0–9, Keypad *, Keypad 0–9, …",
            "Start with 0–9, Keypad *, Keypad 0–9, … or the disc · Keypad",
            "status-start-keypad-disc",
        ),
        (
            &odyssey2::KEYBOARD,
            "0–3, 5–9, Q",
            "Start keys · 0–3, 5–9, Q · Console keyboard",
            "status-start-keys-remapped",
        ),
        (
            &coleco::HAND_KEYS,
            "",
            "Start keys · Keypad",
            "status-start-keys-unbound",
        ),
    ] {
        let keys = StartKeys {
            device,
            bindings: bindings.into(),
        };
        let mut model = running(&EMPTY);
        model.audience = top_ui::shell::Audience::Player;
        model.status.keypad = true;
        model.status.start_keys = Some(&keys);
        let mut gallery = gallery();
        gallery.frame(model, [], |_, _| {});
        let shown = gallery.see().frame(model, [], |_, _| {});
        shown.dump(scene);
        assert!(description(&shown, label).contains("Settings → Controls"));
        let click = shown.click(Role::Button, label);
        let clicked = gallery.frame(model, [click], |_, _| {});
        assert!(
            clicked
                .output
                .commands
                .contains(&ShellCommand::ToggleKeypad)
        );
        model.status.movie = Some(MovieReading {
            mode: MovieMode::Playing,
            turn: 1,
            end: 100,
            rerecords: 0,
            tainted: false,
            unchecked: false,
            diverged: false,
        });
        gallery.frame(model, [], |_, _| {});
        let replay = gallery.frame(model, [], |_, _| {});
        assert!(replay.find(Role::Button, label).is_none());
    }
}

/// A shaded copy into the sample bitmap's rows.
fn jag_blit() -> top_host_api::JagBlit {
    use top_host_api::{JagBlit, JagBlitEnd};

    let mut registers = [0; top_host_api::JAG_BLIT_REGISTERS];
    registers[0] = 0x3000;
    registers[1] = 4 << 3 | 1 << 9 | 8 << 11;
    registers[9] = 0x4000;
    registers[10] = registers[1];
    registers[14] = 1 | 1 << 12;
    registers[15] = 8 << 16 | 32;
    JagBlit {
        vc: 500,
        registers,
        end: JagBlitEnd::Finished,
        ticks: 120,
        reads: 64,
        writes: 64,
        spans: vec![(0x3000, 64)],
        ..JagBlit::default()
    }
}

/// Two passes: a bitmap and a taken branch, one of them cut off.
fn jag_sample() -> top_host_api::JagVideoView {
    use std::sync::Arc;
    use top_host_api::{
        JAG_LINE_WORDS, JagBitmap, JagOpEnd, JagOpLine, JagOpObject, JagVideoIrq, JagVideoView,
    };

    let branch = JagOpObject {
        address: 0x1000,
        header: 3 | 100 << 3 | 1 << 14 | (0x2000 >> 3) << 24,
        next: Some(0x2000),
        taken: true,
        ticks: 6,
        ..JagOpObject::default()
    };
    let bitmap = JagOpObject {
        address: 0x2000,
        header: (0x3000 >> 3) << 43 | 8 << 14 | 40 << 3,
        attributes: Some(3 << 12 | 1 << 15 | 4 << 18 | 4 << 28 | 1 << 47),
        words: 32,
        ticks: 40,
        ..JagOpObject::default()
    };
    let line = |vc: u16, end: JagOpEnd| {
        let mut owners = vec![0; JAG_LINE_WORDS];
        owners[16..48].fill(2);
        Arc::new(JagOpLine {
            vc,
            end,
            ticks: 46,
            phrases: 9,
            objects: vec![branch, bitmap],
            words: vec![0; JAG_LINE_WORDS],
            owners,
            rgb: vec![[200, 40, 40]; JAG_LINE_WORDS],
            ..JagOpLine::default()
        })
    };
    let clut: Vec<u16> = (0..=255).map(|index| index * 0x0101).collect();
    let clut_rgb: Vec<[u8; 3]> = (0..=255).map(|index| [index, 0, 255 - index]).collect();
    JagVideoView {
        recording: true,
        hc: 0x500,
        vc: 0x829,
        int1_enabled: 1,
        int1_pending: 9,
        olp: 0x1000,
        registers: vec![("VMODE", 7), ("VI", 507)],
        clut,
        clut_cry: clut_rgb.clone(),
        clut_rgb,
        buffers: [vec![0; JAG_LINE_WORDS], vec![0; JAG_LINE_WORDS]],
        buffer_rgb: [
            vec![[0, 80, 0]; JAG_LINE_WORDS],
            vec![[0, 0, 80]; JAG_LINE_WORDS],
        ],
        lines: vec![line(40, JagOpEnd::Finished), line(42, JagOpEnd::CutOff)],
        irqs: vec![JagVideoIrq {
            at: 1234,
            sources: 1,
            hc: 0,
            vc: 507,
        }],
        blits: top_host_api::JagBlitFrame {
            blits: vec![Arc::new(jag_blit())],
            omitted: 3,
            whole: true,
        },
        bitmap: Some(JagBitmap {
            width: 32,
            height: 8,
            pixels: vec![Some([0, 200, 200]); 256],
        }),
        ..JagVideoView::default()
    }
}

fn jag_page(page: top_ui::debugger::JagPage) -> State {
    let view = jag_sample();
    let mut viewers = top_ui::debugger::JagViewers::default();
    let mut gallery = gallery();
    gallery.page([], |ui| {
        let _ = viewers.show_video(ui, page, &view);
    });
    gallery.see().page([], |ui| {
        let _ = viewers.show_video(ui, page, &view);
    })
}

#[test]
fn jag_objects_page_lists_passes_objects_and_branches() {
    // GOLDEN: `design-jag-objects.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = jag_page(top_ui::debugger::JagPage::Objects);
    state.node(Role::Label, "OLP $001000 · OBF 0 · 2 lines recorded");
    state.node(Role::Label, "Object list at VC 40");
    state.node(Role::Label, "VC<Y → $002000 taken");
    state.node(Role::Button, "Save PNG…");
    state.dump("jag-objects");
}

#[test]
fn jag_line_buffer_page_names_the_scanned_bank() {
    // GOLDEN: `design-jag-line-buffers.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = jag_page(top_ui::debugger::JagPage::LineBuffers);
    state.node(Role::Label, "Buffer A · scanning out");
    state.node(Role::Label, "Buffer B · OP write buffer");
    state.dump("jag-line-buffers");
}

#[test]
fn jag_clut_page_decodes_the_selected_entry() {
    // GOLDEN: `design-jag-clut.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = jag_page(top_ui::debugger::JagPage::Clut);
    state.node(Role::Label, "Entry 0 · $0000");
    state.dump("jag-clut");
}

#[test]
fn jag_blit_page_lists_commands_and_says_when_the_log_was_cut() {
    // GOLDEN: `design-jag-blits.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = jag_page(top_ui::debugger::JagPage::Blits);
    state.node(Role::Label, "Commands: 1 · 120 ticks");
    state.node(Role::Label, "Log cut: 3 more commands not kept.");
    state.node(Role::Label, "Gouraud: on · Z: off");
    state.dump("jag-blits");
}

#[test]
fn jag_timing_page_names_beam_and_interrupts() {
    // GOLDEN: `design-jag-timing.png` via TOP_UI_DUMP. Not stored in the repo.
    let state = jag_page(top_ui::debugger::JagPage::Timing);
    state.node(Role::Label, "Beam: HC 256 (half 2) · VC 41 (field 1)");
    state.node(Role::Label, "INT1 pending: Video, PIT");
    state.dump("jag-timing");
}

fn jag_device_page(mut show: impl FnMut(&mut egui::Ui)) -> State {
    let mut gallery = gallery();
    gallery.page([], &mut show);
    gallery.see().page([], show)
}

#[test]
fn jag_audio_page_shows_clock_and_both_streams() {
    use top_host_api::{JagAudioView, JagHistory};
    let view = JagAudioView {
        divider: 8,
        mode: 5,
        sclk_millihz: Some(1_477_550_000),
        output: JagHistory {
            entries: vec![[5000, -6000]; 256],
            omitted: 42,
        },
        cd_input: JagHistory {
            entries: vec![[0, 1000]; 256],
            omitted: 0,
        },
        ..JagAudioView::default()
    };
    let state = jag_device_page(|ui| top_ui::debugger::JagViewers::show_audio(ui, &view));
    state.node(Role::Label, "Effective SCLK");
    state.node(Role::Label, "I²S output");
    state.node(Role::Label, "CD-DA input");
    state.node(Role::Label, "42 older entries dropped");
    state.dump("jag-audio");
}

#[test]
fn jag_cd_page_shows_fifo_and_dsa() {
    use top_host_api::{JagCdSession, JagCdView, JagDsaWord, JagHistory, JagSector, PceCdTrack};
    let view = JagCdView {
        disc: Some(0),
        fifo: vec![0x0102_0304],
        latched_low: Some(0x0304),
        sessions: vec![
            JagCdSession {
                first_track: 1,
                lead_out: 450,
                tracks: vec![PceCdTrack {
                    data: false,
                    index_one: 150,
                }],
            },
            JagCdSession {
                first_track: 2,
                lead_out: 850,
                tracks: vec![PceCdTrack {
                    data: true,
                    index_one: 550,
                }],
            },
        ],
        dsa: JagHistory {
            entries: vec![
                (90, JagDsaWord::Command(0x0301)),
                (180, JagDsaWord::Response(0x2002)),
            ],
            omitted: 0,
        },
        sectors: JagHistory {
            entries: vec![JagSector {
                at: 200,
                disc: Some(0),
                frame: 550,
                readable: true,
            }],
            omitted: 0,
        },
        ..JagCdView::default()
    };
    let state = jag_device_page(|ui| top_ui::debugger::JagViewers::show_cd(ui, &view));
    state.node(Role::Label, "FIFO (32-bit words)");
    state.node(Role::Label, "01020304");
    state.node(Role::DisclosureTriangle, "DSA command and response log");
    state.node(Role::DisclosureTriangle, "Session 2 TOC");
    state.dump("jag-cd");
}

#[test]
fn jag_cd_bios_page_shows_player_hardware_before_the_first_call() {
    use top_host_api::{JagCdBiosView, JagCdPlayer, JagCdPosition, JagCdTransport};

    let mut view = JagCdBiosView {
        live: JagCdPlayer {
            transport: JagCdTransport::Paused,
            volume: 128,
            to_jerry: true,
            sub_control: 0xf2,
            sub_data: 0x0110,
            position: Some(JagCdPosition {
                track: 12,
                index: 1,
                data: false,
                relative: 82,
                absolute: 4500 + 74,
            }),
            dsp_pc: Some(0xf1_b000),
            gpu_pc: None,
        },
        ..JagCdBiosView::default()
    };
    let mut viewers = top_ui::debugger::JagViewers::default();
    let state = jag_device_page(|ui| viewers.show_cd_bios(ui, &view));
    state.node(Role::Label, "CD player and VLM hardware · live");
    state.node(Role::Label, "Paused");
    state.node(Role::Label, "Volume 128/255");
    state.node(Role::Label, "to Jerry");
    state.node(
        Role::Label,
        "Q · Track 12 (audio) · Index 1 · Track time 00:01:07 · Disc time 01:00:74",
    );
    state.node(Role::Label, "SBCNTRL $000000F2 · SUBDATA $0110");
    state.node(Role::Label, "DSP PC $F1B000 · GPU PC —");
    view.live.position = None;
    let state = jag_device_page(|ui| viewers.show_cd_bios(ui, &view));
    state.node(Role::Label, "No valid Q position");
}

#[test]
fn jag_cd_bios_page_lists_calls_with_their_documented_arguments() {
    use top_host_api::{
        JagCdBiosCall, JagCdBiosEnd, JagCdBiosResult, JagCdBiosRow, JagCdBiosView, JagHistory,
    };
    let row = |start, call, d0, end| JagCdBiosRow {
        start,
        call,
        return_pc: Some(0x5000),
        data: [d0, 0, 0],
        address: [0x4000, 0x8000],
        version: Some(0x0405),
        player: top_host_api::JagCdPlayer {
            transport: top_host_api::JagCdTransport::Reset,
            ..top_host_api::JagCdPlayer::default()
        },
        end,
    };
    let view = JagCdBiosView {
        calls: JagHistory {
            entries: vec![
                row(
                    100,
                    JagCdBiosCall::Mode,
                    3,
                    JagCdBiosEnd::Returned {
                        at: 350,
                        result: JagCdBiosResult::ErrFlag(0),
                    },
                ),
                row(400, JagCdBiosCall::Ack, 0, JagCdBiosEnd::Running),
            ],
            omitted: 0,
        },
        ..JagCdBiosView::default()
    };
    let mut viewers = top_ui::debugger::JagViewers::default();
    let mut gallery = gallery();
    let mut draw = |ui: &mut egui::Ui| viewers.show_cd_bios(ui, &view);
    gallery.page([], &mut draw);
    let state = gallery.see().page([], &mut draw);
    state.node(Role::Label, "D0 $0003  double speed, data");
    state.node(Role::Label, "err_flag $00000000");
    state.node(Role::Label, "250");
    state.node(Role::Label, "running");
    state.dump("jag-cd-bios");
    assert!(state.find(Role::Label, "Drive held in reset").is_none());
    let selected = gallery.page([state.click(Role::Button, "CD_mode")], draw);
    selected.node(Role::Label, "Hardware on entry to CD_mode");
    selected.node(Role::Label, "Drive held in reset");
    selected.node(Role::Label, "No disc");
}

#[test]
fn jag_save_page_browses_the_private_image() {
    use top_host_api::{JagSaveDevice, JagSaveView};
    let view = JagSaveView {
        generation: 1,
        bytes: vec![0xab; 128],
    };
    let mut viewers = top_ui::debugger::JagViewers::default();
    let state = jag_device_page(|ui| viewers.show_save(ui, JagSaveDevice::Cartridge, Some(&view)));
    state.node(Role::Label, "Save devices");
    state.node(Role::Label, "128 bytes · generation 1");
    state.dump("jag-saves");
}

#[test]
fn jag_ports_page_shows_live_registers_and_ports() {
    use top_host_api::{JagController, JagControllerPort, JagPortsView};
    let view = JagPortsView {
        latch: 0x800e,
        words: [0xfffe, 0xff7f],
        ports: [
            JagControllerPort {
                device: JagController::TeamTap,
                sockets: 3,
                ..JagControllerPort::default()
            },
            JagControllerPort {
                device: JagController::MouseAmiga,
                phase: [2, 1],
                ..JagControllerPort::default()
            },
        ],
    };
    let state = jag_device_page(|ui| top_ui::debugger::JagViewers::show_ports(ui, &view));
    state.node(Role::Label, "Controller ports");
    state.node(Role::Label, "Team Tap");
    state.node(Role::Label, "Amiga mouse");
    state.dump("jag-ports");
}

#[test]
fn jag_bus_timeline_lists_waiters_refresh_and_page_changes() {
    // GOLDEN: design-jag-bus-timeline.png via TOP_UI_DUMP.
    use top_host_api::{JagBusEntry, JagBusField, JagBusLoad, JagBusView};

    let view = JagBusView {
        field: Some(std::sync::Arc::new(JagBusField {
            start: 100,
            end: 140,
            masters: vec![
                (
                    "68000",
                    JagBusLoad {
                        busy: 20,
                        transfers: 1,
                        wait: 0,
                    },
                ),
                (
                    "GPU",
                    JagBusLoad {
                        busy: 15,
                        transfers: 1,
                        wait: 25,
                    },
                ),
                (
                    "Refresh",
                    JagBusLoad {
                        busy: 5,
                        transfers: 1,
                        wait: 0,
                    },
                ),
            ],
            entries: vec![
                JagBusEntry::Page {
                    at: 100,
                    bank: 0,
                    row: 2,
                    address: 0x1000,
                },
                JagBusEntry::Span {
                    start: 100,
                    end: 120,
                    owner: Some(0),
                    waiting: 2,
                },
                JagBusEntry::Span {
                    start: 120,
                    end: 125,
                    owner: Some(2),
                    waiting: 2,
                },
            ],
            truncated: true,
        })),
        ..JagBusView::default()
    };
    let mut viewers = top_ui::debugger::JagViewers::default();
    let mut gallery = gallery();
    gallery.page([], |ui| {
        let _ = viewers.show_bus(ui, &view);
    });
    let state = gallery.see().page([], |ui| {
        let _ = viewers.show_bus(ui, &view);
    });
    state.node(Role::Label, "Bus arbitration");
    state.node(Role::Label, "DRAM bank 0 · Open row 2");
    state.node(Role::Label, "120–125");
    state.node(
        Role::Label,
        "Timeline cut at the recording limit. Occupancy covers the entire field.",
    );
    state.dump("jag-bus-timeline");
}

/// The rows the desktop offers for a Jaguar: the session's own, and the
/// console and port rows of the host.
fn jaguar_rows(cd: bool) -> GalleryOptions {
    use top_host_api::{EnhancementClass, OptionDef, OptionValue};
    let (categories, session) = top_session::jag::option_schema(cd);
    let row = |key: &str, label: &str, values: &[(&str, &str)], default: &str| OptionDef {
        key: key.into(),
        label: label.into(),
        description: label.into(),
        category: Some("jag_machine".into()),
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: default.into(),
        takes_effect_on_load: !key.starts_with("jag_port_"),
        enhancement: Some(EnhancementClass::Configuration),
    };
    let mut rows = vec![
        row(
            "jag_region",
            "Video standard",
            &[("ntsc", "NTSC (60 Hz)"), ("pal", "PAL (50 Hz)")],
            "ntsc",
        ),
        row(
            "jag_boot_rom",
            "Boot ROM",
            &[("auto", "Automatic"), ("k", "Series K"), ("m", "Model M")],
            "auto",
        ),
    ];
    if cd {
        rows.push(row(
            "jag_cd_unit",
            "CD BIOS",
            &[("retail", "Retail"), ("developer", "Developer")],
            "retail",
        ));
        rows.push(row(
            "jag_memory_track_chip",
            "Memory Track",
            &[("atmel", "Atmel flash"), ("off", "Not fitted")],
            "atmel",
        ));
    }
    rows.extend(session);
    for (key, label) in [
        ("jag_port_1", "Controller port 1"),
        ("jag_port_2", "Controller port 2"),
    ] {
        rows.push(row(
            key,
            label,
            &[
                ("none", "Nothing connected"),
                ("pad", "Jaguar Control Pad"),
                ("tap", "Team Tap"),
                ("rotary", "Rotary controller"),
            ],
            "pad",
        ));
    }
    GalleryOptions(categories, rows)
}

/// The library sidebar lists Jaguar and Jaguar CD as two systems.
#[test]
fn jaguar_and_jaguar_cd_are_two_library_systems() {
    use top_ui::game_list::{CartridgeDetails, Game, GameId, GameList, System};

    let mut list = GameList::default();
    list.set_games(
        [
            (1, "Synthetic Cartridge Game", "Jaguar", System::Jaguar),
            (2, "Synthetic Disc Game", "Jaguar CD", System::JaguarCd),
        ]
        .map(|(id, title, system, catalogue_system)| Game {
            id: GameId(id),
            title: title.into(),
            details: CartridgeDetails::default(),
            sha1: None,
            system: Some(system.into()),
            catalogue_system,
            region: None,
            size_bytes: Some(2_097_152),
            date_added: None,
            favourite: false,
            last_played: None,
        }),
    );
    let mut gallery = gallery();
    gallery.page([], |ui| {
        list.show(ui);
    });
    // GOLDEN: `design-jaguar-library.png` via TOP_UI_DUMP. Not stored in the repo.
    let shown = gallery.see().page([], |ui| {
        list.show(ui);
    });
    for name in ["Atari - Jaguar, 1 game", "Atari - Jaguar CD, 1 game"] {
        shown.node(Role::Button, name);
    }
    shown.dump("jaguar-library");
}

/// The Jaguar BIOS, settings and controls pages.
#[test]
#[allow(clippy::too_many_lines)] // One fixture per screen.
fn jaguar_bios_settings_and_controls_screens() {
    use top_ui::game_list::System;
    use top_ui::settings::{
        BindingRow, BiosPage, BiosRow, ControlsPage, DeviceCatalog, PortBindings,
    };

    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let row = |key, label, status: &str, warning| BiosRow {
        key,
        label,
        status: status.into(),
        detail: label.to_string(),
        overridden: false,
        warning,
        alternative_boot: None,
        candidates: Vec::new(),
    };
    // A first start: nothing is in the BIOS folder yet.
    let bios = BiosPage {
        images: vec![],
        scan: None,
        folder: "/home/player/TopEmu/BIOS".into(),
        folder_overridden: false,
        note: None,
        rows: vec![
            row("jag_boot", "Jaguar boot ROM", "Not found", true),
            row("jag_wave", "Jaguar DSP wave ROM", "Not found", true),
            row("jag_cd_bios", "Jaguar CD BIOS · Retail", "Not found", true),
            row(
                "jag_cd_bios_developer",
                "Jaguar CD BIOS · Developer",
                "Not found",
                true,
            ),
            row(
                "jag_memory_track",
                "Jaguar Memory Track cartridge",
                "Optional · none chosen",
                false,
            ),
        ],
    };
    let action = |name: &str, key: &str, controller: Option<&str>| BindingRow {
        action: name.into(),
        keyboard: Some(key.into()),
        controller: controller.map(Into::into),
        ..BindingRow::default()
    };
    let options = jaguar_rows(true);
    let controls = ControlsPage {
        catalog: DeviceCatalog::default(),
        options: options
            .1
            .iter()
            .filter(|row| row.key.starts_with("jag_port_"))
            .cloned()
            .collect(),
        players: vec![],
        conflict: None,
        vibration: vec![],
        keys: vec![],
        ports: vec![PortBindings {
            title: "Port 1".into(),
            device: None,
            rows: vec![
                action("Up", "Up", Some("Controller 1 D-pad up")),
                action("C", "A", Some("Controller 1 West")),
                action("B", "S", Some("Controller 1 South")),
                action("A", "D", Some("Controller 1 East")),
                action("Pause", "Return", Some("Controller 1 Start")),
                action("Option", "Backspace", Some("Controller 1 Back")),
                action("Keypad 4", "Numpad 4", Some("Controller 1 L1")),
                action("Keypad #", "Numpad .", None),
            ],
        }],
    };
    let mut gallery = gallery();
    // GOLDEN: `design-jaguar-bios.png`, `design-jaguar-controls.png`,
    // `design-jaguar-game.png` and `design-jaguar-cd-game.png` via
    // TOP_UI_DUMP. Not stored in the repo.
    for (scene, page, cd) in [
        ("jaguar-bios", 0, true),
        ("jaguar-controls", 1, false),
        ("jaguar-game", 2, false),
        ("jaguar-cd-game", 2, true),
    ] {
        let options = jaguar_rows(cd);
        let system = if cd { System::JaguarCd } else { System::Jaguar };
        let model = SettingsModel {
            options: &options,
            running_options: None,
            systems: &[System::Jaguar, System::JaguarCd],
            game_system: Some(system),
            video: None,
            audio_output: None,
            guest_diagnostics: None,
            audience: top_ui::shell::Audience::Player,
            show_enhanced_psg: false,
            shared_console_note: None,
            shared_controls_note: None,
            system_note: None,
            global: &global,
            per_game: &per_game,
            running_game: None,
            integrity_mode: false,
            cartridge: None,
            folders: None,
            library: None,
            bios: Some(&bios),
            controls: Some(&controls),
            hotkeys: None,
            playback: None,
            solar_light: None,
            master_volume: None,
            audio_latency: None,
            save_diagnostic_logs: None,
            console_window: None,
            enhanced_psg_running: None,
            ngcd_card_prep: None,
            achievements: None,
            libretro: None,
        };
        let mut window = SettingsWindow::default();
        let mut draw = |gallery: &mut Gallery| {
            gallery.see().page([], |ui| {
                let opener = ui.button("Open");
                if !window.is_open() {
                    match page {
                        0 => window.open_bios_for(&opener, system),
                        1 => window.open_controls_for(&opener, system),
                        _ => window.open_game(&opener, "jag".into(), "Synthetic Game".into()),
                    }
                }
                window.show(ui, &model);
            })
        };
        draw(&mut gallery);
        draw(&mut gallery).dump(scene);
    }
}

/// The keyboards and keypads that players can press on screen.
const PANELS: [&top_host_api::DeviceKeys; 5] = [
    &top_session::A5200_KEYPAD,
    &top_session::jag::KEYPAD,
    &top_session::odyssey2::KEYBOARD,
    &top_session::coleco::HAND_KEYS,
    &top_session::intv::KEYS,
];

/// A keyboard wider than those, with Shift on two caps.
const WIDE_KEYBOARD: top_host_api::DeviceKeys = {
    use top_host_api::{
        DeviceKeys,
        controls::Hint,
        keys::{Cap, KeySize, KeySpec},
    };
    const fn cap(mark: &'static str, code: u8, width: u8) -> Cap {
        Cap::Key { mark, code, width }
    }
    const fn key(code: u8, key: &'static str, modifier: bool) -> KeySpec {
        KeySpec {
            code,
            key,
            label: key,
            usage: [0; 2],
            hint: Hint::None,
            quick: false,
            modifier,
        }
    }
    DeviceKeys {
        key: "test-keyboard",
        size: KeySize::Wide,
        rows: &[
            &[
                cap("A", 0, 20),
                cap("B", 100, 20),
                Cap::Gap { width: 2 },
                cap("C", 255, 20),
            ],
            &[
                cap("SHIFT", 200, 8),
                Cap::Gap { width: 46 },
                cap("SHIFT", 200, 8),
            ],
        ],
        keys: &[
            key(200, "shift", true),
            key(0, "a", false),
            key(100, "b", false),
            key(255, "c", false),
        ],
        characters: &[],
        serial: false,
        tap: 1,
    }
};

/// Every cap of a panel as `(row, column, mark, code)`, in reading order.
fn caps(
    keys: &'static top_host_api::DeviceKeys,
) -> impl Iterator<Item = (usize, usize, &'static str, u8)> {
    keys.rows.iter().enumerate().flat_map(|(row, caps)| {
        caps.iter()
            .filter_map(|cap| match *cap {
                top_host_api::keys::Cap::Key { mark, code, .. } => Some((mark, code)),
                top_host_api::keys::Cap::Gap { .. } => None,
            })
            .enumerate()
            .map(move |(column, (mark, code))| (row, column, mark, code))
    })
}

/// The caps on screen, in reading order: name and bounds in points.
fn caps_on_screen(
    shown: &State,
    keys: &'static top_host_api::DeviceKeys,
) -> Vec<(String, egui::Rect)> {
    let marks: std::collections::BTreeSet<_> = caps(keys).map(|(_, _, mark, _)| mark).collect();
    let mut buttons: Vec<_> = shown
        .tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Button)
        .filter_map(|(_, node)| {
            let name = node.label().filter(|name| marks.contains(name))?;
            let bounds = node.bounds()?;
            #[allow(clippy::cast_possible_truncation)]
            let rect = egui::Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            Some((name.to_owned(), rect))
        })
        .collect();
    buttons.sort_by(|(_, one), (_, other)| {
        (one.top(), one.left())
            .partial_cmp(&(other.top(), other.left()))
            .unwrap()
    });
    buttons
}

fn keys_held(codes: &[u8]) -> top_ui::keypad::KeypadAction {
    top_ui::keypad::KeypadAction::Keys {
        path: top_host_api::DevicePath::port(0),
        keys: codes
            .iter()
            .fold(top_host_api::KeySet::EMPTY, |set, &code| set.with(code)),
    }
}

/// An open panel of one device, and what it asked for since the last look.
struct Panel {
    gallery: Gallery,
    keypad: top_ui::keypad::Keypad,
    devices: [(top_host_api::DevicePath, &'static top_host_api::DeviceKeys); 1],
    actions: Vec<top_ui::keypad::KeypadAction>,
    attached: Option<bool>,
    picture: Option<top_ui::TextureHandle>,
    picture_problem: Option<&'static str>,
    card_area: Option<top_ui::keypad::CardArea>,
}

impl Panel {
    /// The colour of the player's picture in [`Self::choose_picture`].
    const CARD: [u8; 3] = [40, 60, 90];

    fn new(
        keys: &'static top_host_api::DeviceKeys,
        takes_pad: bool,
        window: Option<[u32; 2]>,
    ) -> Self {
        let mut panel = Self {
            gallery: Gallery {
                window,
                ..gallery()
            },
            keypad: top_ui::keypad::Keypad::default(),
            devices: [(top_host_api::DevicePath::port(0), keys)],
            attached: None,
            actions: Vec::new(),
            picture: None,
            picture_problem: None,
            card_area: None,
        };
        panel.keypad.open(takes_pad);
        panel.pass([]);
        panel
    }

    fn pass(&mut self, events: impl IntoIterator<Item = UiEvent>) -> State {
        let Self {
            gallery,
            keypad,
            devices,
            actions,
            attached,
            picture,
            picture_problem,
            card_area,
        } = self;
        gallery.page(events, |ui| {
            actions.extend(keypad.show(
                ui.ctx(),
                &top_ui::keypad::KeypadModel {
                    devices,
                    labels: None,
                    key_names: &[],
                    picture: picture.as_ref(),
                    picture_problem: *picture_problem,
                    card_area: *card_area,
                    calibrate: false,
                    attached: *attached,
                    typing: None,
                },
            ));
        })
    }

    /// Give the panel a picture of one colour.
    fn choose_picture(&mut self, size: [usize; 2]) {
        let Self {
            gallery, picture, ..
        } = self;
        let [red, green, blue] = Self::CARD;
        gallery.page([], |ui| {
            *picture = Some(ui.ctx().load_texture(
                "synthetic card",
                egui::ColorImage::filled(size, egui::Color32::from_rgb(red, green, blue)),
                egui::TextureOptions::LINEAR,
            ));
        });
    }

    fn pointer(&mut self, at: egui::Pos2, pressed: bool) {
        self.pass([UiEvent::PointerButton {
            pos: [at.x * SCALE, at.y * SCALE],
            button: top_ui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }

    fn taken(&mut self) -> Vec<top_ui::keypad::KeypadAction> {
        std::mem::take(&mut self.actions)
    }
}

#[test]
fn a_mouse_presses_every_key_of_every_panel() {
    for keys in PANELS {
        let mut panel = Panel::new(keys, false, None);
        let shown = panel.pass([]);
        let on_screen = caps_on_screen(&shown, keys);
        assert_eq!(
            on_screen.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            caps(keys).map(|(_, _, mark, _)| mark).collect::<Vec<_>>(),
            "{}",
            keys.key
        );
        for ((name, rect), (_, _, _, code)) in on_screen.into_iter().zip(caps(keys)) {
            panel.pass([UiEvent::PointerMoved([
                rect.center().x * SCALE,
                rect.center().y * SCALE,
            ])]);
            panel.pointer(rect.center(), true);
            assert_eq!(panel.taken(), [keys_held(&[code])], "{} {name}", keys.key);
            // Held for as long as the button is.
            panel.pass([]);
            assert_eq!(panel.taken(), []);
            panel.pointer(rect.center(), false);
            assert_eq!(panel.taken(), [keys_held(&[])], "{} {name}", keys.key);
        }
        assert!(panel.keypad.is_open());
    }
}

#[test]
fn a_controller_presses_every_key_of_every_panel() {
    use top_ui::{PadAction, keypad::KeypadAction};

    for keys in PANELS {
        for (row, column, mark, code) in caps(keys) {
            let mut panel = Panel::new(keys, true, None);
            for step in std::iter::repeat_n(PadAction::Down, row)
                .chain(std::iter::repeat_n(PadAction::Right, column))
            {
                panel.pass([pad_press(step)]);
            }
            assert_eq!(panel.taken(), []);
            panel.pass([pad_press(PadAction::Confirm)]);
            assert_eq!(
                panel.taken(),
                [keys_held(&[code]), keys_held(&[]), KeypadAction::Close],
                "{} {mark}",
                keys.key
            );
            assert!(!panel.keypad.is_open());
        }
    }
}

/// Shift by a controller waits for the next key, and that key closes the
/// window.
#[test]
fn a_controller_holds_a_modifier_for_the_next_key() {
    use top_ui::{PadAction, keypad::KeypadAction};

    assert_eq!(WIDE_KEYBOARD.validate(), Ok(()));
    let mut panel = Panel::new(&WIDE_KEYBOARD, true, None);
    panel.pass([pad_press(PadAction::Down)]);
    panel.pass([pad_press(PadAction::Confirm)]);
    assert_eq!(panel.taken(), [keys_held(&[200])]);
    assert!(panel.keypad.is_open());
    panel.pass([pad_press(PadAction::Up)]);
    panel.pass([pad_press(PadAction::Confirm)]);
    assert_eq!(
        panel.taken(),
        [keys_held(&[0, 200]), keys_held(&[]), KeypadAction::Close]
    );
}

/// The keys of a wide keyboard get narrower with the window, but not too
/// narrow for a finger. Below that the keyboard scrolls, and a controller's
/// selection stays in sight.
#[test]
fn a_wide_keyboard_fits_a_narrow_window() {
    let keys = &top_session::odyssey2::KEYBOARD;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let window = |points: f32| Some([(points * SCALE) as u32, (600. * SCALE) as u32]);

    let mut panel = Panel::new(keys, false, window(560.));
    let shown = panel.pass([]);
    let on_screen = caps_on_screen(&shown, keys);
    assert_eq!(on_screen.len(), 49);
    for (name, rect) in on_screen {
        assert!((44. ..56.).contains(&rect.width()), "{name} {rect:?}");
        assert!(rect.left() >= 0. && rect.right() <= 560., "{name} {rect:?}");
    }

    let mut panel = Panel::new(keys, true, window(320.));
    for _ in 0..9 {
        panel.pass([pad_press(top_ui::PadAction::Right)]);
    }
    // The scroll is animated.
    let mut shown = panel.pass([]);
    for _ in 0..60 {
        shown = panel.pass([]);
    }
    let on_screen = caps_on_screen(&shown, keys);
    let (_, last) = on_screen.iter().find(|(name, _)| name == "0").unwrap();
    assert!((last.width() - 44.).abs() < 0.1, "{last:?}");
    assert!(last.left() >= 0. && last.right() <= 320., "{last:?}");
}

/// A controller's first press that closes is the last one the window takes.
#[test]
fn nothing_is_pressed_after_the_press_that_closes() {
    use top_ui::{PadAction, keypad::KeypadAction};

    let mut panel = Panel::new(PANELS[1], true, None);
    panel.pass([pad_press(PadAction::Back), pad_press(PadAction::Confirm)]);
    assert_eq!(panel.taken(), [KeypadAction::Close]);

    let mut panel = Panel::new(PANELS[1], true, None);
    panel.pass([PadAction::Confirm, PadAction::Right, PadAction::Confirm].map(pad_press));
    assert_eq!(
        panel.taken(),
        [keys_held(&[0]), keys_held(&[]), KeypadAction::Close]
    );
}

/// A device that goes away with a key held is told that the key is up.
#[test]
fn a_device_that_leaves_lets_its_keys_go() {
    use top_ui::keypad::{KeypadAction, KeypadModel};

    let mut panel = Panel::new(&WIDE_KEYBOARD, true, None);
    panel.pass([pad_press(top_ui::PadAction::Down)]);
    panel.pass([pad_press(top_ui::PadAction::Confirm)]);
    assert_eq!(panel.taken(), [keys_held(&[200])]);
    let Panel {
        gallery, keypad, ..
    } = &mut panel;
    let mut actions = Vec::new();
    gallery.page([], |ui| {
        actions.extend(keypad.show(
            ui.ctx(),
            &KeypadModel {
                devices: &[],
                labels: None,
                key_names: &[],
                picture: None,
                picture_problem: None,
                card_area: None,
                calibrate: false,
                attached: None,
                typing: None,
            },
        ));
    });
    assert_eq!(actions, [keys_held(&[]), KeypadAction::Close]);
    assert!(!keypad.is_open());
}

/// Two devices of different kinds share the window, and choosing one lets the
/// keys of the other go.
#[test]
fn the_window_offers_the_keys_of_the_chosen_device() {
    use top_host_api::{DevicePath, KeySet};
    use top_ui::keypad::{Keypad, KeypadAction, KeypadModel};

    let mut gallery = gallery();
    let mut keypad = Keypad::default();
    keypad.open(false);
    let model = KeypadModel {
        devices: &[
            (DevicePath::port(0), &WIDE_KEYBOARD),
            (DevicePath::CONSOLE, &top_session::jag::KEYPAD),
        ],
        labels: None,
        key_names: &[],
        picture: None,
        picture_problem: None,
        card_area: None,
        calibrate: false,
        attached: None,
        typing: None,
    };
    let mut actions = Vec::new();
    let mut draw = |ui: &mut egui::Ui| actions.extend(keypad.show(ui.ctx(), &model));
    gallery.page([], &mut draw);
    let shown = gallery.page([], &mut draw);
    assert!(shown.find(Role::Button, "#").is_none());
    // A click leaves Shift held.
    gallery.page([shown.click(Role::Button, "SHIFT")], &mut draw);
    let shown = gallery.page([], &mut draw);
    gallery.page([shown.click(Role::Button, "Console")], &mut draw);
    gallery.page([], &mut draw);
    let shown = gallery.page([], &mut draw);
    assert!(shown.find(Role::Button, "SHIFT").is_none());
    gallery.page([shown.click(Role::Button, "#")], &mut draw);
    let console = |keys| KeypadAction::Keys {
        path: DevicePath::CONSOLE,
        keys,
    };
    assert_eq!(
        actions,
        [
            keys_held(&[200]),
            keys_held(&[]),
            console(KeySet::EMPTY.with(11)),
            console(KeySet::EMPTY),
        ]
    );
}

/// The Jaguar keypad: neutral, with a player's overlay picture, and with a
/// picture that cannot be read.
#[test]
fn the_jaguar_keypad_is_neutral_or_carries_the_players_picture() {
    use top_ui::keypad::{Keypad, KeypadModel};

    // GOLDEN: `design-jaguar-keypad.png`, `design-jaguar-keypad-overlay.png`
    // and `design-jaguar-keypad-problem.png` via TOP_UI_DUMP. Not stored in
    // the repo.
    for (scene, overlay, problem) in [
        ("jaguar-keypad", false, None),
        ("jaguar-keypad-overlay", true, None),
        (
            "jaguar-keypad-problem",
            false,
            Some("The picture could not be read."),
        ),
    ] {
        let mut gallery = gallery();
        let mut keypad = Keypad::default();
        keypad.open(false);
        let mut picture = None;
        let mut actions = Vec::new();
        let mut draw = |ui: &mut egui::Ui| {
            if overlay && picture.is_none() {
                picture = Some(ui.ctx().load_texture(
                    "synthetic overlay",
                    egui::ColorImage::filled([200, 320], egui::Color32::from_rgb(40, 60, 90)),
                    egui::TextureOptions::LINEAR,
                ));
            }
            actions.extend(keypad.show(
                ui.ctx(),
                &KeypadModel {
                    devices: &[(top_host_api::DevicePath::port(0), &top_session::jag::KEYPAD)],
                    labels: None,
                    key_names: &[],
                    picture: picture.as_ref(),
                    picture_problem: problem,
                    card_area: None,
                    calibrate: false,
                    attached: None,
                    typing: None,
                },
            ));
        };
        gallery.page([], &mut draw);
        let shown = gallery.see().page([], &mut draw);
        for name in ["1", "0", "#"] {
            shown.node(Role::Button, name);
        }
        assert_eq!(
            shown.find(Role::CheckBox, "Keys on the picture").is_some(),
            overlay
        );
        shown.dump(scene);
    }
}

/// Turning on **Keys on the picture** puts clickable key outlines inside the
/// insets on the card picture and reveals the four inset sliders (ADR-0067 C5).
#[test]
fn keys_on_the_picture_places_clickable_outlines_on_the_card() {
    use top_host_api::{DevicePath, KeySet};
    use top_ui::keypad::{CardArea, Keypad, KeypadAction, KeypadModel};

    let mut gallery = gallery();
    let mut keypad = Keypad::default();
    keypad.open(false);
    let mut picture = None;
    let mut card_area = None;
    let mut pass = |events: Option<UiEvent>, area: Option<CardArea>| {
        let mut actions = Vec::new();
        let shown = gallery.page(events, |ui| {
            if picture.is_none() {
                picture = Some(ui.ctx().load_texture(
                    "synthetic card",
                    egui::ColorImage::filled([200, 320], egui::Color32::from_rgb(40, 60, 90)),
                    egui::TextureOptions::LINEAR,
                ));
            }
            actions.extend(keypad.show(
                ui.ctx(),
                &KeypadModel {
                    devices: &[(DevicePath::port(0), &top_session::jag::KEYPAD)],
                    labels: Some("5=Jump"),
                    key_names: &[],
                    picture: picture.as_ref(),
                    picture_problem: None,
                    card_area: area,
                    calibrate: false,
                    attached: None,
                    typing: None,
                },
            ));
        });
        (shown, actions)
    };
    pass(None, card_area);
    let (shown, actions) = pass(None, card_area);
    assert!(actions.is_empty());
    let toggle = shown.click(Role::CheckBox, "Keys on the picture");
    let (_, actions) = pass(Some(toggle), card_area);
    assert_eq!(
        actions,
        [KeypadAction::SetCardArea {
            path: DevicePath::port(0),
            area: Some(CardArea::default()),
            settled: true,
        }]
    );
    card_area = Some(CardArea {
        left: 100,
        top: 250,
        right: 100,
        bottom: 50,
    });
    pass(None, card_area);
    let (shown, actions) = pass(None, card_area);
    assert!(actions.is_empty());
    for slider in ["Left", "Top", "Right", "Bottom"] {
        shown.node(Role::Slider, slider);
    }
    let click = shown.click(Role::Button, "5: Jump");
    let (_, actions) = pass(Some(click), card_area);
    assert_eq!(
        actions,
        [
            KeypadAction::Keys {
                path: DevicePath::port(0),
                keys: KeySet::EMPTY.with(4),
            },
            KeypadAction::Keys {
                path: DevicePath::port(0),
                keys: KeySet::EMPTY,
            },
        ]
    );
}

/// An Intellivision card slides over the keypad: the card shows through each of
/// the twelve keys, a mouse still presses them, and the rest of the card
/// presses nothing.
#[test]
fn an_intellivision_card_shows_through_twelve_keys_that_a_mouse_presses() {
    let keys = &top_session::intv::KEYS;
    let mut panel = Panel::new(keys, false, None);
    panel.choose_picture([200, 320]);
    panel.card_area = Some(top_ui::keypad::CardArea {
        left: 100,
        top: 250,
        right: 100,
        bottom: 50,
    });
    // The window fades in over a few passes, and the card with it.
    for _ in 0..15 {
        panel.pass([]);
    }
    panel.gallery.see();
    let shown = panel.pass([]);
    shown.dump("intellivision-keypad-card");
    let on_screen = caps_on_screen(&shown, keys);
    assert_eq!(
        on_screen.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        caps(keys).map(|(_, _, mark, _)| mark).collect::<Vec<_>>()
    );
    let is_card = |at: egui::Pos2| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let [x, y] = [at.x, at.y].map(|points| (points * SCALE) as usize);
        let start = (y * shown.size[0] as usize + x) * 4;
        shown.pixels[start..start + 3]
            .iter()
            .zip(Panel::CARD)
            .all(|(&seen, card)| seen.abs_diff(card) <= 2)
    };
    let margin = on_screen[0].1.center_top() - egui::vec2(0., 20.);
    assert!(is_card(margin));
    for (index, (name, rect)) in on_screen.iter().enumerate() {
        assert!(is_card(rect.center()), "{name}");
        for (other, next) in &on_screen[index + 1..] {
            assert!(!rect.intersects(*next), "{name} {other}");
        }
    }
    assert_eq!(panel.taken(), []);
    for ((name, rect), (_, _, _, code)) in on_screen.iter().zip(caps(keys)) {
        let at = rect.center();
        panel.pass([UiEvent::PointerMoved([at.x * SCALE, at.y * SCALE])]);
        panel.pointer(at, true);
        assert_eq!(panel.taken(), [keys_held(&[code])], "{name}");
        panel.pointer(at, false);
        assert_eq!(panel.taken(), [keys_held(&[])], "{name}");
    }
    panel.pass([UiEvent::PointerMoved([margin.x * SCALE, margin.y * SCALE])]);
    panel.pointer(margin, true);
    panel.pointer(margin, false);
    assert_eq!(panel.taken(), []);
}

/// A card that cannot be shown leaves the plain Intellivision keypad, says why,
/// and can be removed, even when its insets are still in the settings.
#[test]
fn an_intellivision_card_that_cannot_be_shown_leaves_the_plain_keypad() {
    use top_ui::keypad::{CardArea, KeypadAction};

    const PROBLEM: &str = "The picture could not be read.";
    let keys = &top_session::intv::KEYS;
    let mut panel = Panel::new(keys, false, None);
    let plain = panel.pass([]);
    let sizes = |shown: &State| -> Vec<_> {
        caps_on_screen(shown, keys)
            .into_iter()
            .map(|(name, rect)| (name, rect.size().round()))
            .collect()
    };
    assert!(plain.find(Role::Button, "Remove picture").is_none());

    panel.picture_problem = Some(PROBLEM);
    panel.card_area = Some(CardArea::default());
    panel.pass([]);
    let shown = panel.pass([]);
    assert_eq!(sizes(&shown), sizes(&plain));
    shown.node(Role::Label, PROBLEM);
    assert!(shown.find(Role::CheckBox, "Keys on the picture").is_none());
    panel.pass([shown.click(Role::Button, "Enter")]);
    assert_eq!(panel.taken(), [keys_held(&[11]), keys_held(&[])]);
    let shown = panel.pass([]);
    panel.pass([shown.click(Role::Button, "Remove picture")]);
    assert_eq!(panel.taken(), [KeypadAction::RemovePicture]);

    panel.picture_problem = None;
    panel.card_area = None;
    panel.pass([]);
    let shown = panel.pass([]);
    assert_eq!(sizes(&shown), sizes(&plain));
    assert!(shown.find(Role::Label, PROBLEM).is_none());
    assert!(shown.find(Role::Button, "Remove picture").is_none());
}

/// A picture too wide or too tall to hold the keys stays above them, whatever
/// the settings ask for, so every key keeps its size.
#[test]
fn a_picture_with_no_room_for_the_keys_stays_above_them() {
    const ON_PICTURE: &str = "Keys on the picture";
    let keys = &top_session::intv::KEYS;
    // Each key takes clicks on 24 points or more a side from about 2.5:1 to
    // 1:4.5. At 276×96 its cell has 24 points, but not the part inside it.
    for (size, fits) in [
        ([2048, 1], false),
        ([1, 2048], false),
        ([400, 100], false),
        ([276, 96], false),
        ([100, 800], false),
        ([500, 200], true),
        ([200, 320], true),
        ([200, 800], true),
    ] {
        let mut panel = Panel::new(keys, false, None);
        let plain = caps_on_screen(&panel.pass([]), keys);
        panel.choose_picture(size);
        panel.card_area = Some(top_ui::keypad::CardArea::default());
        panel.pass([]);
        let shown = panel.pass([]);
        let on_picture = shown.find(Role::CheckBox, ON_PICTURE).is_some();
        assert_eq!(on_picture, fits, "{size:?}");
        shown.node(Role::Button, "Remove picture");
        let now = caps_on_screen(&shown, keys);
        assert_eq!(now.len(), 12, "{size:?}");
        for ((name, before), (_, after)) in plain.iter().zip(&now) {
            if fits {
                let least = after.width().min(after.height());
                assert!(least > 23.99, "{size:?} {name}: {least}");
            } else {
                assert_eq!(after.size().round(), before.size().round(), "{size:?}");
            }
        }
        assert_eq!(panel.taken(), []);
        panel.pass([shown.click(Role::Button, "Clear")]);
        assert_eq!(panel.taken(), [keys_held(&[9]), keys_held(&[])]);
    }
}

/// Insets that leave almost nothing of the picture do not make the keys too
/// small to click, and the player can still change them.
#[test]
fn insets_never_make_the_keys_on_a_picture_too_small_to_click() {
    use top_ui::keypad::CardArea;

    let keys = &top_session::intv::KEYS;
    let most = CardArea::MAX_SUM;
    for size in [[200, 320], [500, 200]] {
        for (left, top, right, bottom) in [
            (most, most, 0, 0),
            (0, 0, most, most),
            (most / 2, most / 2, most / 2, most / 2),
        ] {
            let mut panel = Panel::new(keys, false, None);
            panel.choose_picture(size);
            panel.card_area = Some(CardArea {
                left,
                top,
                right,
                bottom,
            });
            panel.pass([]);
            let shown = panel.pass([]);
            shown.node(Role::CheckBox, "Keys on the picture");
            let now = caps_on_screen(&shown, keys);
            assert_eq!(now.len(), 12, "{size:?}");
            for (name, rect) in &now {
                let least = rect.width().min(rect.height());
                assert!(least > 23.99, "{size:?} {left} {top} {name}: {least}");
            }
            assert_eq!(panel.taken(), []);
            panel.pass([shown.click(Role::Button, "Clear")]);
            assert_eq!(panel.taken(), [keys_held(&[9]), keys_held(&[])]);
        }
    }
}

/// A device with declared keys on the Controls page draws a clickable key panel
/// above the accessible list of keys (ADR-0067 §7, step 5).
#[test]
fn the_controls_page_shows_a_clickable_key_panel_above_the_key_list() {
    use top_ui::game_list::System;
    use top_ui::settings::{
        BindingRow, BindingTarget, ControlsPage, KeySection, PortBindings, SettingsModel,
        SettingsWindow,
    };

    let options = GalleryOptions(Vec::new(), Vec::new());
    let global = BTreeMap::new();
    let per_game = BTreeMap::new();
    let key_rows: Vec<_> = top_session::intv::KEYS
        .keys
        .iter()
        .map(|key| BindingRow {
            action: key.label.into(),
            keyboard: Some(key.label.into()),
            ..BindingRow::default()
        })
        .collect();
    let controls = ControlsPage {
        ports: vec![PortBindings {
            title: "Left controller".into(),
            device: None,
            rows: vec![],
        }],
        keys: vec![KeySection {
            port: 0,
            device: &top_session::intv::KEYS,
            rows: key_rows,
            row_offset: 0,
            typing_start: None,
            layout: None,
            picker: None,
        }],
        ..ControlsPage::default()
    };
    let mut gallery = gallery();
    let mut window = SettingsWindow::default();
    let model = SettingsModel {
        options: &options,
        running_options: None,
        systems: &[System::Intellivision],
        game_system: Some(System::Intellivision),
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        audience: top_ui::shell::Audience::Player,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global: &global,
        per_game: &per_game,
        running_game: None,
        integrity_mode: false,
        cartridge: None,
        folders: None,
        library: None,
        bios: None,
        controls: Some(&controls),
        hotkeys: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    };
    let mut pass = |events: Option<UiEvent>| {
        gallery.page(events, |ui| {
            let button = ui.button("Settings");
            if !window.is_open() {
                window.open_controls_for(&button, System::Intellivision);
            }
            let _ = window.show(ui, &model);
        })
    };
    pass(None);
    let shown = pass(None);
    // Both the clickable panel cap and the accessible list row are present.
    shown.node(Role::Button, "Key 1 on left controller");
    shown.node(Role::Button, "1 on left controller");
    shown.node(Role::Button, "Clear on left controller");
    let click = shown.click(Role::Button, "Key 1 on left controller");
    pass(Some(click));
    assert_eq!(window.capturing(), Some(BindingTarget { port: 0, row: 0 }));
}

/// The save manager with no game, a cartridge save, the CD unit's saves held
/// by a running game, and a refused import.
#[test]
fn jaguar_save_manager_states() {
    use top_ui::jag_saves::{self, Model, Store};

    let store = |name: &str, path: &str, bytes, in_use| Store {
        name: name.into(),
        path: path.into(),
        bytes,
        in_use,
    };
    let cartridge = [store(
        "Cartridge EEPROM",
        "/home/player/TopEmu/Saves/synthetic.srm",
        Some(128),
        false,
    )];
    let cd = [
        store(
            "CD unit EEPROM (all discs)",
            "/home/player/TopEmu/Saves/jag-cd-butch2-eeprom.srm",
            Some(128),
            true,
        ),
        store(
            "Memory Track (all discs)",
            "/home/player/TopEmu/Saves/jag-cd-butch2-memory-track-at29c010.srm",
            None,
            true,
        ),
    ];
    let choose = "Open a game's settings to manage its cartridge save.";
    let refused = "The file has 100 bytes, but this save needs 128.";
    // GOLDEN: `design-jaguar-saves-{empty,cartridge,cd-in-use,confirm,error}.png`
    // via TOP_UI_DUMP. Not stored in the repo.
    for (scene, stores, empty, message, confirming) in [
        ("jaguar-saves-empty", &[][..], Some(choose), None, None),
        ("jaguar-saves-cartridge", &cartridge[..], None, None, None),
        ("jaguar-saves-cd-in-use", &cd[..], None, None, None),
        ("jaguar-saves-confirm", &cartridge[..], None, None, Some(0)),
        (
            "jaguar-saves-error",
            &cartridge[..],
            None,
            Some(refused),
            None,
        ),
    ] {
        let mut gallery = gallery();
        let mut open = true;
        let mut confirm = confirming;
        let model = Model {
            stores,
            empty,
            message,
            failed: message.is_some(),
        };
        let mut draw = |ui: &mut egui::Ui| {
            let _ = jag_saves::draw(ui, &model, &mut open, &mut confirm);
        };
        gallery.page([], &mut draw);
        let shown = gallery.see().page([], &mut draw);
        if !stores.is_empty() {
            shown.node(Role::Button, "Refresh saves");
        }
        shown.dump(scene);
    }
}

/// The performance panel's Jaguar bus, before the first field and after.
#[test]
fn jaguar_performance_panel_shows_the_bus_by_processor() {
    use top_ui::shell::performance::{JagMaster, PanelData};

    let master = |name, held, waiting, transfers| JagMaster {
        name,
        held,
        waiting,
        transfers,
    };
    // GOLDEN: `design-jaguar-performance-waiting.png` and
    // `design-jaguar-performance.png` via TOP_UI_DUMP. Not stored in the repo.
    for (scene, masters) in [
        ("jaguar-performance-waiting", Vec::new()),
        (
            "jaguar-performance",
            vec![
                master("68000", 0.12, 0.08, 14_200),
                master("GPU", 0.21, 0.04, 31_000),
                master("DSP", 0.06, 0.02, 4_100),
                master("Object Processor", 0.34, 0.01, 52_400),
                master("Blitter", 0.18, 0.05, 40_300),
            ],
        ),
    ] {
        let data = PanelData {
            frame_ms: vec![16.6, 16.7, 16.8],
            budget_ms: 16.7,
            measured_ms: 16.7,
            speed: 1.,
            fields: 60,
            jaguar: Some(masters),
            ..PanelData::default()
        };
        let mut gallery = gallery();
        let mut draw = |ui: &mut egui::Ui| {
            let _ = data.show(ui);
        };
        gallery.page([], &mut draw);
        let shown = gallery.see().page([], &mut draw);
        shown.node(Role::Label, "Memory bus by processor");
        shown.dump(scene);
    }
}

/// The refusals a Jaguar game can meet: missing firmware and a flattened
/// disc image.
#[test]
fn jaguar_launch_refusals() {
    // GOLDEN: `design-jaguar-missing-firmware.png` and
    // `design-jaguar-flattened-disc.png` via TOP_UI_DUMP. Not stored in the
    // repo.
    for (scene, title, line, action) in [
        (
            "jaguar-missing-firmware",
            "\u{201c}Synthetic Cartridge Game\u{201d} did not start",
            "The Jaguar boot ROM was not found. Choose it in Settings \u{2192} BIOS.",
            Some("Open BIOS settings\u{2026}"),
        ),
        (
            "jaguar-flattened-disc",
            "\u{201c}Synthetic Disc Game\u{201d} did not start",
            "This disc image does not keep the two sessions of a Jaguar CD, so the console cannot \
             boot it. A flattened CHD does this; use the CUE/BIN dump it was made from.",
            None,
        ),
    ] {
        let lines = vec![line.to_owned()];
        let message = Message {
            title,
            lines: &lines,
            detail: None,
            action,
            secondary: None,
            dismiss: None,
        };
        let mut gallery = gallery();
        let model = running(&EMPTY);
        for _ in 0..2 {
            gallery.frame(model, [], |ui, _| {
                let _ = ask(ui, &message);
            });
        }
        let shown = gallery.see().frame(model, [], |ui, _| {
            let _ = ask(ui, &message);
        });
        shown.node(Role::Dialog, title);
        shown.dump(scene);
    }
}

#[test]
fn xegs_controller_types_chords_until_a_pointer_takes_over_or_the_panel_closes() {
    use top_ui::{PadAction, keypad::KeypadAction};

    let keys = &top_session::a8::KEYBOARD;
    let mut panel = Panel::new(keys, true, None);
    panel.attached = Some(false);
    panel.pass([pad_press(PadAction::Confirm)]);
    assert_eq!(panel.taken(), [KeypadAction::Attach]);
    panel.attached = Some(true);
    panel.pass([]);
    let shown = panel.pass([]);
    let buttons = caps_on_screen(&shown, keys);
    assert_eq!(buttons.len(), caps(keys).count());
    let space = buttons
        .iter()
        .find(|(name, _)| name == "Space")
        .unwrap()
        .1
        .center();
    assert!(panel.keypad.takes_pad());

    // Down from Esc through Tab and Control to Shift. Latch both modifiers.
    for action in [
        PadAction::Down,
        PadAction::Down,
        PadAction::Confirm,
        PadAction::Down,
        PadAction::Confirm,
        PadAction::Up,
        PadAction::Right,
    ] {
        panel.pass([pad_press(action)]);
    }
    assert!(panel.taken().is_empty());
    panel.pass([pad_press(PadAction::Confirm)]);
    assert_eq!(panel.taken(), [keys_held(&[0x42, 0x40, 0x3f])]);
    assert!(panel.keypad.is_open() && panel.keypad.takes_pad());
    for _ in 0..5 {
        panel.pass([]);
    }
    assert!(panel.taken().is_empty());
    panel.pass([]);
    panel.pass([]);
    assert_eq!(panel.taken(), [keys_held(&[])]);
    panel.pass([UiEvent::PointerMoved([space.x * SCALE, space.y * SCALE])]);
    panel.pointer(space, true);
    assert!(!panel.keypad.takes_pad());
    assert_eq!(panel.taken(), [keys_held(&[0x21])]);
    panel.pass([pad_press(PadAction::Back)]);
    assert!(panel.keypad.is_open());
    assert_eq!(panel.keypad.close(), Some(keys_held(&[])));
    assert_eq!(panel.keypad.close(), None);
}

#[test]
fn atari_xegs_console_bar_and_on_screen_keyboard() {
    let mut gallery = gallery();
    let board = BoardReading {
        short: "8K",
        full: "8 KB cartridge. From the cartridge header.",
        console: Some(ConsoleReading::xegs(true)),
        ..ATARI_BOARD
    };
    let state = gallery.settled(atari(&EMPTY, &board));
    for name in ["Reset", "Start", "Select", "Option", "On-screen keyboard"] {
        state.node(Role::Button, name);
    }
    state.node(Role::CheckBox, "Keyboard");
    state.dump("xegs-console-bar");

    let mut keyboard = top_ui::keypad::Keypad::default();
    keyboard.open(true);
    for (attached, scene) in [(true, "xegs-keyboard"), (false, "xegs-keyboard-unplugged")] {
        let model = top_ui::keypad::KeypadModel {
            devices: &[(
                top_host_api::DevicePath::CONSOLE,
                &top_session::a8::KEYBOARD,
            )],
            labels: None,
            key_names: &[],
            picture: None,
            picture_problem: None,
            card_area: None,
            calibrate: false,
            attached: Some(attached),
            typing: Some(false),
        };
        let mut draw = |ui: &mut egui::Ui| {
            keyboard.show(ui.ctx(), &model);
        };
        gallery.page([], &mut draw);
        let state = gallery.see().page([], &mut draw);
        state.node(Role::Button, "Return");
        assert_eq!(state.find(Role::Button, "Plug in").is_some(), !attached);
        state.dump(scene);
    }
}

/// Declared printed-card key names appear under marks on the panel (with
/// port-specific cards overriding shared ones) and inside borderless key
/// pickers drawn at each player's side of the screen (ADR-0067 C1, C2, §5.3).
#[test]
fn declared_card_names_appear_on_panel_and_borderless_key_picker_overlay() {
    use top_host_api::DevicePath;
    use top_ui::keypad::{KeyCardNames, KeyPickerModel, Keypad, KeypadModel, show_key_pickers};

    let cards = [
        KeyCardNames {
            device: top_session::intv::KEYS.key,
            port: None,
            names: &[("digit-1", "Fire"), ("digit-2", "Shield")],
        },
        KeyCardNames {
            device: top_session::intv::KEYS.key,
            port: Some(1),
            names: &[("digit-1", "Pass")],
        },
    ];
    let mut panel_gallery = gallery();
    let mut keypad = Keypad::default();
    keypad.open(false);
    let model = KeypadModel {
        devices: &[
            (DevicePath::port(0), &top_session::intv::KEYS),
            (DevicePath::port(1), &top_session::intv::KEYS),
        ],
        labels: None,
        key_names: &cards,
        picture: None,
        picture_problem: None,
        card_area: None,
        calibrate: false,
        attached: None,
        typing: None,
    };
    let mut draw = |ui: &mut egui::Ui| {
        let _ = keypad.show(ui.ctx(), &model);
    };
    panel_gallery.page([], &mut draw);
    let shown = panel_gallery.page([], &mut draw);
    shown.node(Role::Button, "1: Fire");
    shown.node(Role::Button, "2: Shield");

    // Switch to Port 2: port-specific card overrides `digit-1` ("Pass") while
    // `digit-2` falls back to the shared card ("Shield").
    panel_gallery.page([shown.click(Role::Button, "Port 2")], &mut draw);
    let shown = panel_gallery.page([], &mut draw);
    shown.node(Role::Button, "1: Pass");
    shown.node(Role::Button, "2: Shield");

    // Players 1, 2, and 3 borderless key pickers render without any Window
    // (including two same-side players 1 & 3 partitioned vertically).
    let pickers = [
        KeyPickerModel {
            player: 0,
            path: DevicePath::port(0),
            keys: &top_session::intv::KEYS,
            selected: 0,
            held: Some(top_session::intv::KEYS.keys[0].code),
            key_names: &cards,
            labels: None,
        },
        KeyPickerModel {
            player: 1,
            path: DevicePath::port(1),
            keys: &top_session::intv::KEYS,
            selected: 4,
            held: None,
            key_names: &cards,
            labels: None,
        },
        KeyPickerModel {
            player: 2,
            path: DevicePath::port(2),
            keys: &top_session::A5200_KEYPAD,
            selected: 0,
            held: None,
            key_names: &[],
            labels: None,
        },
    ];
    let rect = Some(top_gfx::Rect {
        x: 0,
        y: 0,
        width: 1152,
        height: 720,
    });
    let mut picker_gallery = gallery();
    let shown = picker_gallery.page([], |ui| {
        show_key_pickers(ui.ctx(), rect, &pickers);
    });
    assert!(shown.find(Role::Window, "Keypad").is_none());
}

#[test]
fn input_roll_gallery_only_primary_drag_paints_and_pending_commands_disable_edits() {
    use top_ui::{
        PointerButton,
        input_roll::{Action, Column, Pad, Page, Panel, Row},
    };

    let mut gallery = gallery();
    let mut panel = Panel::default();
    let pad = Pad { seat: 0, port: 0 };
    panel.update(Page {
        turns: 40..42,
        focus: 40,
        current: Some(40),
        columns: vec![Column {
            pad,
            buttons: vec![(1, "B".into())],
        }],
        rows: (40..42)
            .map(|turn| Row {
                turn,
                pads: vec![0],
                others: 0,
            })
            .collect(),
        markers: vec![(40, "First".into()), (41, "Last".into())],
        samples: vec![],
        keyframes: vec![],
        rerecords: 0,
    });
    let mut actions = Vec::new();
    gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), true)));
    let busy = gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), true)));
    busy.node(Role::Label, "Updating the movie…");
    let click = busy.click(Role::Button, "Seek");
    gallery.page([click], |ui| actions.extend(panel.show(ui.ctx(), true)));
    assert!(actions.is_empty());
    gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), false)));
    let shown = gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), false)));
    let column = shown.node(Role::Button, "B").1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let cell = |label| {
        let row = shown.node(Role::Label, label).1.bounds().unwrap();
        [
            f64::midpoint(column.x0, column.x1) as f32 * SCALE,
            f64::midpoint(row.y0, row.y1) as f32 * SCALE,
        ]
    };
    let first = cell("First");
    let last = cell("Last");
    for button in [
        PointerButton::Secondary,
        PointerButton::Middle,
        PointerButton::Primary,
    ] {
        let event = |pos, pressed| UiEvent::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut draw = |ui: &mut egui::Ui| actions.extend(panel.show(ui.ctx(), false));
        gallery.page(
            [UiEvent::PointerMoved(first), event(first, true)],
            &mut draw,
        );
        gallery.page([UiEvent::PointerMoved(last)], &mut draw);
        gallery.page([event(last, false)], draw);
        if button != PointerButton::Primary {
            assert!(actions.is_empty());
        }
    }
    assert_eq!(
        actions,
        [Action::Paint {
            turns: 40..42,
            pad,
            mask: 1,
            pressed: true,
        }]
    );
}

#[test]
fn input_roll_gallery_edits_rows_and_seeks_the_selected_turn() {
    use top_ui::input_roll::{Action, Column, Pad, Page, Panel, Row, Sample};

    let mut gallery = gallery();
    let mut panel = Panel::default();
    let pad = Pad { seat: 0, port: 0 };
    panel.update(Page {
        turns: 40..49,
        focus: 42,
        current: Some(43),
        columns: vec![Column {
            pad,
            buttons: vec![(1, "B".into()), (2, "A".into()), (8, "Start".into())],
        }],
        rows: (40..49)
            .map(|turn| Row {
                turn,
                pads: vec![if turn < 44 { 2 } else { 8 }],
                others: usize::from(turn == 42),
            })
            .collect(),
        markers: vec![(42, "Door".into())],
        samples: vec![Sample {
            turn: 42,
            index: 4,
            kind: top_host_api::HostEventKind::Mouse {
                port: 1,
                dx: 4,
                dy: -2,
                buttons: 1,
            },
        }],
        keyframes: vec![40],
        rerecords: 5,
    });
    let mut actions = Vec::new();
    gallery.page([], |ui| actions.extend(panel.show(ui.ctx(), false)));
    let mut shown = gallery
        .see()
        .page([], |ui| actions.extend(panel.show(ui.ctx(), false)));
    shown.dump("input-roll");
    for name in [
        "Seek",
        "Insert rows",
        "Delete rows",
        "Remove marker",
        "Save movie and close",
    ] {
        let click = shown.click(Role::Button, name);
        shown = gallery.page([click], |ui| actions.extend(panel.show(ui.ctx(), false)));
    }
    assert_eq!(
        actions,
        [
            Action::Seek(42),
            Action::Insert {
                at: 42,
                count: 1,
                hold: false
            },
            Action::Delete(42..43),
            Action::Marker(42, None),
            Action::Close,
        ]
    );
}
