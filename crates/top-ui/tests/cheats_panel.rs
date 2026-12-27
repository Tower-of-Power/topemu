// SPDX-License-Identifier: MPL-2.0
//! The cheats side panel, drawn through the bridge and reference
//! painter beside a running game. `TOP_UI_DUMP=<dir>` writes the
//! scene as `cheats-panel.png` for a person to look at.

use std::num::NonZeroU64;

use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_host_api::Ratio;
use top_ui::{
    Painter, UiBridge, UiEvent, UiInput,
    accesskit::{Role, TreeUpdate},
    game_list::GameId,
    shell::{
        AudioBand, AudioState, BoardReading, BoardSource, GameVideo, RunningGame, SLOT_COUNT,
        SavedSlot, Shell, ShellModel, ShellStatus, SpeedBand, SpeedReading,
        cheats::{Action, Entry, Panel},
    },
};

const SIZE: [u32; 2] = [1500, 840];
const EMPTY: [Option<SavedSlot<'_>>; SLOT_COUNT] = [None; SLOT_COUNT];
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
            board: Some(&BOARD),
            ..ShellStatus::default()
        },
        ..ShellModel::default()
    }
}

struct Harness {
    bridge: UiBridge,
    painter: Painter,
    backend: Reference,
    shell: Shell,
    tick: u32,
}

impl Harness {
    fn frame(&mut self, panel: &mut Panel) -> (TreeUpdate, Vec<Action>, Vec<u8>) {
        self.tick += 1;
        let mut actions = Vec::new();
        let frame = self.bridge.run(
            UiInput {
                size: SIZE,
                scale: 1.5,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            Vec::<UiEvent>::new(),
            |ui| {
                let mut draw = |ui: &mut egui::Ui| actions = panel.show(ui);
                self.shell
                    .show_with_panels(ui, running(&EMPTY), None, None, Some(&mut draw), None);
            },
        );
        if self.tick == 1 {
            self.backend
                .configure_surface(&SurfaceConfig { size: SIZE })
                .unwrap();
        }
        let mut target = self.backend.begin_frame().unwrap();
        self.painter
            .paint(
                &mut self.backend,
                &mut target,
                frame.pixels_per_point,
                frame.textures,
                &frame.meshes,
                |msg| panic!("{msg}"),
            )
            .unwrap();
        self.backend
            .end_frame(target, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut pixels = vec![0; (SIZE[0] * SIZE[1] * 4) as usize];
        self.backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        (frame.accessibility.unwrap(), actions, pixels)
    }
}

fn labels(tree: &TreeUpdate) -> Vec<&str> {
    tree.nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Label)
        .filter_map(|(_, node)| node.label().or_else(|| node.value()))
        .collect()
}

#[test]
fn cheats_panel_lists_entries_and_an_add_form() {
    let mut harness = Harness {
        bridge: UiBridge::default(),
        painter: Painter::default(),
        backend: Reference::default(),
        shell: Shell::default(),
        tick: 0,
    };
    harness.shell.library.view.cheats = true;
    let mut panel = Panel::default();
    panel.entries = vec![
        Entry {
            name: "Unlimited rings".into(),
            detail: "Game Genie · SCRA-BJX0".into(),
            enabled: true,
            user: false,
            error: None,
        },
        Entry {
            name: "My RAM code".into(),
            detail: "RAM code · FF0010:ABCD".into(),
            enabled: false,
            user: true,
            error: None,
        },
    ];
    // Settle two passes: panel sizing is only stable once known.
    harness.frame(&mut panel);
    let (tree, actions, pixels) = harness.frame(&mut panel);
    assert!(actions.is_empty());
    let text = labels(&tree);
    for want in [
        "Cheats",
        "Unlimited rings",
        "Game Genie · SCRA-BJX0",
        "My RAM code",
        "Add code",
    ] {
        assert!(text.contains(&want), "missing {want:?} in {text:?}");
    }
    assert!(!pixels.is_empty());
    if let Some(dir) = std::env::var_os("TOP_UI_DUMP") {
        let path = std::path::Path::new(&dir).join("cheats-panel.png");
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create(path).unwrap()),
            SIZE[0],
            SIZE[1],
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
    }
}

#[test]
fn cheats_panel_shows_why_an_entry_cannot_be_enabled() {
    let mut harness = Harness {
        bridge: UiBridge::default(),
        painter: Painter::default(),
        backend: Reference::default(),
        shell: Shell::default(),
        tick: 0,
    };
    harness.shell.library.view.cheats = true;
    let mut panel = Panel::default();
    panel.entries = vec![Entry {
        name: "Broken code".into(),
        detail: "Game Genie · SCRA-BJXI".into(),
        enabled: false,
        user: false,
        error: Some("The character 'I' is not used by this code format.".into()),
    }];
    harness.frame(&mut panel);
    let (tree, _, _) = harness.frame(&mut panel);
    assert!(
        labels(&tree).contains(&"The character 'I' is not used by this code format."),
        "{:?}",
        labels(&tree)
    );
}

#[test]
fn cheats_panel_empty_state_explains_itself() {
    let mut harness = Harness {
        bridge: UiBridge::default(),
        painter: Painter::default(),
        backend: Reference::default(),
        shell: Shell::default(),
        tick: 0,
    };
    harness.shell.library.view.cheats = true;
    let mut panel = Panel::default();
    harness.frame(&mut panel);
    let (tree, _, _) = harness.frame(&mut panel);
    assert!(labels(&tree).contains(&"No cheats are known for this game yet."));
}
