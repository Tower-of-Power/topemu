// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 scenes for the design gallery, backed by synthetic host views.

use super::{EMPTY, Gallery, GalleryOptions, State, atari};
use egui::{
    Theme,
    accesskit::{Action, ActionRequest, Role, TreeId},
};
use std::collections::BTreeMap;
use top_host_api::{
    A2600Channel, A2600Sound, A7800_LINE_TICKS, A7800AudioMix, A7800AudioView, A7800Cdl,
    A7800CdlFlags, A7800CpuBusEvent, A7800CpuBusRow, A7800CpuBusView, A7800CpuWait, A7800Device,
    A7800DisplayListView, A7800DisplayObject, A7800DisplayRow, A7800DisplayZone, A7800DmaCapture,
    A7800DmaCutoff, A7800DmaEvent, A7800DmaEventKind, A7800FetchedByte, A7800FetchedInstruction,
    A7800GraphicsRequest, A7800GraphicsView, A7800Image, A7800MemoryRegion, A7800Page,
    A7800PokeyAudio, A7800Probe, A7800RegisterDevice, A7800Ym2151Audio, A7800Ym2151Channel,
    AddressSpace, DebugCpu, DebugError, EnhancementClass, LastWriter, ListingLine, Location,
    OptionDef, OptionValue, Probe, Register, Rule, RuleId, SourceId, StepUnit, Time,
};
use top_ui::{
    UiEvent,
    debugger::Debugger,
    game_list::{CartridgeDetails, Game, GameId, System},
    settings::{
        BindingRow, BiosPage, BiosRow, CartridgePage, CartridgeSystemPage, ControlsPage,
        PortBindings, SettingsModel, SettingsWindow,
    },
    shell::{Audience, BoardReading, BoardSource, ConsoleReading},
};

const GAME: &str = "gallery-7800";
const TITLE: &str = "Raster Rally";
const RIGHT: &str = "a7800_port_2";
const SYSTEMS: &[System] = &[System::Atari7800];
const HELP: &str =
    "A SaveKey or AtariVox chosen for a game that started without one applies at the next start.";

fn gallery() -> Gallery {
    Gallery {
        window: Some([1440, 960]),
        scale: Some(1.),
        ..Gallery::default()
    }
}

fn save(state: &State, scene: &str, labels: &[&str]) {
    let labels_and_values: Vec<_> = state
        .tree
        .nodes
        .iter()
        .flat_map(|(_, node)| [node.label(), node.value()])
        .flatten()
        .collect();
    for label in labels {
        assert!(
            labels_and_values.iter().any(|text| text.contains(label)),
            "{scene}: missing {label:?} in {labels_and_values:#?}"
        );
    }
    for text in labels_and_values {
        for token in text.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_')) {
            let Some((namespace, tail)) = token.split_once('-') else {
                continue;
            };
            let locale_key = matches!(
                namespace,
                "settings" | "option" | "shell" | "controls" | "debug" | "common" | "library"
            ) && tail
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
                && !tail.is_empty();
            assert!(!locale_key, "{scene}: raw locale key {token:?} in {text:?}");
        }
    }
    state.dump(scene);
}

fn click(state: &State, label: &str) -> UiEvent {
    let (id, _) = state
        .tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.supports_action(Action::Click)
                && (node.label() == Some(label) || node.value() == Some(label))
        })
        .unwrap_or_else(|| panic!("missing clickable {label:?}"));
    UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_node: *id,
        target_tree: TreeId::ROOT,
        data: None,
    })
}

fn option(category: &str, key: &str, label: &str, choices: &[(&str, &str)]) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: String::new(),
        category: Some(category.into()),
        values: choices
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: choices[0].0.into(),
        takes_effect_on_load: matches!(category, "general" | "cartridge"),
        enhancement: (category == "video").then_some(EnhancementClass::FinalPresentation),
    }
}

fn options() -> GalleryOptions {
    GalleryOptions(
        vec![],
        vec![
            option(
                "general",
                "a7800_region",
                "TV standard",
                &[("auto", "Auto"), ("ntsc", "NTSC"), ("pal", "PAL")],
            ),
            option(
                "general",
                "a7800_hsc",
                "Cartridge expansion",
                &[
                    ("auto", "From the game"),
                    ("on", "High Score Cartridge"),
                    ("off", "Off"),
                    ("xm", "XM"),
                ],
            ),
            option(
                "general",
                "a7800_difficulty_left",
                "Left difficulty",
                &[("b", "B (Amateur)"), ("a", "A (Pro)")],
            ),
            option(
                "general",
                "a7800_difficulty_right",
                "Right difficulty",
                &[("b", "B (Amateur)"), ("a", "A (Pro)")],
            ),
            option(
                "video",
                "a7800_palette",
                "Palette",
                &[
                    ("auto", "Console standard"),
                    ("ntsc", "NTSC"),
                    ("pal", "PAL"),
                ],
            ),
            option(
                "video",
                "a7800_artifact",
                "Artifact colors",
                &[
                    ("off", "Off"),
                    ("normal", "On"),
                    ("reversed", "On, colors swapped"),
                ],
            ),
            option(
                "video",
                "a7800_crop",
                "Visible picture",
                &[
                    ("stock", "Television"),
                    ("safe", "Safe TV area"),
                    ("full", "Full raster"),
                ],
            ),
            option(
                "controls",
                "a7800_port_1",
                "Left jack",
                &[("auto", "From the game"), ("proline", "ProLine pad")],
            ),
            option(
                "controls",
                RIGHT,
                "Right jack",
                &[
                    ("auto", "From the game"),
                    ("lightgun", "XG-1 light gun"),
                    ("st-mouse", "Atari ST mouse"),
                    ("snes2atari", "SNES2Atari adapter"),
                    ("atarivox", "SaveKey / AtariVox"),
                ],
            ),
        ],
    )
}

pub(super) fn settings_model<'a>(
    options: &'a GalleryOptions,
    global: &'a BTreeMap<String, String>,
    per_game: &'a BTreeMap<String, BTreeMap<String, String>>,
) -> SettingsModel<'a> {
    SettingsModel {
        options,
        running_options: Some(options),
        systems: SYSTEMS,
        game_system: Some(System::Atari7800),
        running_game: Some(GAME),
        audience: Audience::Player,
        global,
        per_game,
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        integrity_mode: false,
        cartridge: None,
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        playback: None,
        master_volume: None,
        solar_light: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
    }
}

fn settings(
    model: &SettingsModel<'_>,
    tab: Option<&str>,
    theme: Theme,
    open: impl Fn(&mut SettingsWindow, &egui::Response),
) -> State {
    let mut gallery = gallery();
    let mut window = SettingsWindow::default();
    let mut draw = |ui: &mut egui::Ui| {
        ui.ctx().set_theme(theme);
        let opener = ui.button("Open settings");
        if !window.is_open() {
            open(&mut window, &opener);
        }
        window.show(ui, model);
    };
    gallery.page([], &mut draw);
    if let Some(tab) = tab {
        let ready = gallery.page([], &mut draw);
        gallery.page([ready.click(Role::DisclosureTriangle, tab)], &mut draw);
        gallery.page([], &mut draw);
    }
    gallery.see().page([], draw)
}

fn open_game(window: &mut SettingsWindow, opener: &egui::Response) {
    window.open_game(opener, GAME.into(), TITLE.into());
}

#[test]
fn settings_video() {
    let options = options();
    let global = BTreeMap::new();
    let per_game = BTreeMap::from([(
        GAME.into(),
        BTreeMap::from([("a7800_artifact".into(), "normal".into())]),
    )]);
    let model = settings_model(&options, &global, &per_game);

    for (theme, name) in [
        (Theme::Dark, "a7800-video-dark"),
        (Theme::Light, "a7800-video-light"),
    ] {
        let state = settings(&model, Some("Video"), theme, open_game);
        save(
            &state,
            name,
            &["Artifact colors", "NTSC consoles only.", "Visible picture"],
        );
    }
}

#[test]
fn settings_controls() {
    let options = options();
    let global = BTreeMap::new();
    let left = PortBindings {
        title: "Left jack".into(),
        device: Some("a7800_port_1".into()),
        rows: vec![binding("Fire 1", "Z")],
    };
    // These titles model the notes supplied by top-app with each right port.
    for (key, device, note, rows) in [
        (
            "lightgun",
            "XG-1 light gun",
            "mouse aims and fires",
            vec![binding("Trigger", "X")],
        ),
        (
            "st-mouse",
            "Atari ST mouse",
            "mouse or direction keys move it, buttons press its button",
            vec![binding("Mouse button", "X")],
        ),
        (
            "snes2atari",
            "SNES2Atari adapter",
            "SNES pad on the adapter",
            vec![binding("B", "X"), binding("A", "C")],
        ),
    ] {
        let per_game = BTreeMap::from([(
            GAME.into(),
            BTreeMap::from([
                ("a7800_port_1".into(), "proline".into()),
                (RIGHT.into(), key.into()),
            ]),
        )]);
        let controls = ControlsPage {
            ports: vec![
                left.clone(),
                PortBindings {
                    title: format!("Right jack · {note}"),
                    device: Some(RIGHT.into()),
                    rows,
                },
            ],
            ..ControlsPage::default()
        };
        let model = SettingsModel {
            controls: Some(&controls),
            ..settings_model(&options, &global, &per_game)
        };
        let state = settings(&model, Some("Controls"), Theme::Dark, open_game);
        save(
            &state,
            &format!("a7800-controls-{key}"),
            &["Right jack", device, note, HELP],
        );
    }
}

fn binding(action: &str, key: &str) -> BindingRow {
    BindingRow {
        action: action.into(),
        keyboard: Some(key.into()),
        ..BindingRow::default()
    }
}

#[test]
fn settings_general_and_cartridge() {
    const BOARD: &str = "SuperGame · POKEY at $0450 · High Score Cartridge · NTSC";
    let options = options();
    let global = BTreeMap::new();
    let per_game = BTreeMap::from([(
        GAME.into(),
        BTreeMap::from([("a7800_hsc".into(), "on".into())]),
    )]);
    let model = settings_model(&options, &global, &per_game);
    let general = settings(&model, None, Theme::Dark, open_game);
    save(
        &general,
        "a7800-general",
        &[
            "TV standard",
            "Cartridge expansion",
            "High Score Cartridge",
            "Left difficulty",
            "Right difficulty",
        ],
    );

    let cartridge = CartridgePage {
        a7800: true,
        system: Some(CartridgeSystemPage {
            choices: &[("auto", "Auto"), ("a7800", "Atari 7800")],
            selected: "auto".into(),
            status: "Atari 7800 · Cartridge header".into(),
            problem: false,
        }),
        launch_options: vec![(
            option(
                "cartridge",
                "a7800_sound",
                "Sound chip",
                &[("auto", "From the game"), ("pokey-0450", "POKEY at $0450")],
            ),
            Some("pokey-0450".into()),
        )],
        choices: [("auto", "Auto"), ("supergame", "SuperGame")]
            .map(|(key, label)| (key.into(), label.into()))
            .into(),
        selected: "auto".into(),
        in_use: BOARD.into(),
        ..CartridgePage::default()
    };
    let model = SettingsModel {
        cartridge: Some(&cartridge),
        ..model
    };
    let state = settings(&model, None, Theme::Dark, |window, opener| {
        window.open_cartridge(opener, GAME.into(), TITLE.into());
    });
    save(
        &state,
        "a7800-cartridge",
        &["Cartridge", "Cartridge board", "Sound chip", BOARD],
    );
}

#[test]
fn settings_bios() {
    let options = options();
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    for (status, warning, scene) in [
        ("Not found", true, "a7800-bios-missing"),
        ("7800-ntsc.bin · Verified", false, "a7800-bios-present"),
    ] {
        let bios = BiosPage {
            folder: "/home/player/TopEmu/BIOS".into(),
            rows: vec![BiosRow {
                key: "a7800-ntsc-bios",
                label: "Atari 7800 NTSC BIOS",
                status: status.into(),
                detail: "Required for NTSC games.".into(),
                overridden: false,
                warning,
                alternative_boot: None,
                candidates: vec![],
            }],
            ..BiosPage::default()
        };
        let model = SettingsModel {
            bios: Some(&bios),
            ..settings_model(&options, &global, &per_game)
        };
        let state = settings(&model, None, Theme::Dark, |window, opener| {
            window.open_bios_for(opener, System::Atari7800);
        });
        save(
            &state,
            scene,
            &["BIOS", "Atari 7800 NTSC BIOS", status, "Choose file"],
        );
    }
}

#[test]
fn console_bar() {
    let mut gallery = gallery();
    gallery.shell.library.set_games([Game {
        id: GameId(1),
        title: TITLE.into(),
        details: CartridgeDetails::default(),
        sha1: None,
        system: Some("Atari 7800".into()),
        catalogue_system: System::Atari7800,
        region: Some("NTSC".into()),
        size_bytes: Some(0x20_000),
        date_added: None,
        favourite: false,
        last_played: None,
    }]);
    let board = BoardReading {
        short: "SuperGame",
        full: "SuperGame · NTSC",
        source: BoardSource::Header,
        console: Some(ConsoleReading::a7800(false, false, false, [true, false])),
        tape: None,
        pocket: false,
        neogeo: None,
    };
    gallery.page([], |ui| ui.ctx().set_theme(Theme::Dark));
    let state = gallery.settled(atari(&EMPTY, &board));
    state.node(Role::Toolbar, "Console switches");
    let switches = [
        "Reset",
        "Select",
        "Pause",
        "Left difficulty A",
        "Left difficulty B",
        "Right difficulty A",
        "Right difficulty B",
    ];
    for name in switches {
        state.node(Role::Button, name);
    }
    save(&state, "a7800-console-bar", &switches);
}

const SALLY: SourceId = SourceId(0);
const BUS: AddressSpace = AddressSpace(0);
const PC: u16 = 0x8000;
const DLL: u16 = 0x1800;
const DL: u16 = 0x1840;
const GRAPHICS: u16 = 0x9000;
const COLORS: [u32; 4] = [0x0017_2339, 0x005f_cde4, 0x00f3_ba52, 0x00e7_75a1];
const PROGRAM: &[(u16, &[u8], &str)] = &[
    (PC, &[0xa9, 0x40], "LDA #$40"),
    (PC + 2, &[0x85, 0x3c], "STA $3C"),
    (PC + 4, &[0x4c, 0x04, 0x80], "JMP $8004"),
];

struct Board {
    dma: A7800DmaCapture,
}

impl Board {
    fn new() -> Self {
        let line_count = 262;
        let mut events = Vec::new();
        for line in 16..40 {
            let at = line * A7800_LINE_TICKS;
            let dma_end = at + 170 + (line % 8) * 24;
            let mut record = |edge, kind, pc| {
                events.push(A7800DmaEvent {
                    edge,
                    kind,
                    pc,
                    zone: Some(DLL),
                });
            };
            record(
                at + 12,
                A7800DmaEventKind::CpuSlot {
                    end: at + 20,
                    effect: Some(at + 16),
                    slow: false,
                    wait: None,
                },
                Some(PC),
            );
            if line == 16 {
                record(
                    at + 20,
                    A7800DmaEventKind::Register {
                        device: A7800RegisterDevice::Bank,
                        address: 0x8000,
                        register: 0,
                        value: 0,
                        write: true,
                    },
                    Some(PC),
                );
            }
            record(
                at + 32,
                A7800DmaEventKind::Pass {
                    request: at + 24,
                    charged_dots: 72 + u16::try_from(line % 8).unwrap() * 12,
                    release_due: dma_end,
                    cutoff: A7800DmaCutoff::None,
                },
                None,
            );
            record(
                at + 32,
                A7800DmaEventKind::CpuSlot {
                    end: dma_end,
                    effect: None,
                    slow: false,
                    wait: Some(A7800CpuWait::Halt),
                },
                Some(PC),
            );
            record(
                at + 48,
                A7800DmaEventKind::DmaRead {
                    device: None,
                    address: DL,
                    register: None,
                    value: 0x00,
                    ordinal: 1,
                },
                None,
            );
            record(dma_end, A7800DmaEventKind::Release, None);
        }
        Self {
            dma: A7800DmaCapture {
                frame_start: 0,
                line_count,
                since: 0,
                cut: u64::from(line_count) * A7800_LINE_TICKS,
                dropped: 0,
                events,
            },
        }
    }
}

impl A7800Probe for Board {
    fn byte(&self, device: A7800Device, address: u32) -> Option<u8> {
        if device != A7800Device::Maria {
            return None;
        }
        let offset = usize::try_from(address).ok()?;
        self.region_byte(A7800MemoryRegion::Maria, offset)
    }

    fn beam(&self) -> Option<(u16, u16)> {
        Some((120, 39))
    }

    fn zone(&self) -> Option<u16> {
        Some(DLL)
    }

    fn region_len(&self, region: A7800MemoryRegion) -> Option<usize> {
        match region {
            A7800MemoryRegion::ConsoleRam => Some(0x1000),
            A7800MemoryRegion::Maria => Some(32),
            A7800MemoryRegion::CartridgeRom => Some(0x20_000),
            _ => None,
        }
    }

    fn region_byte(&self, region: A7800MemoryRegion, offset: usize) -> Option<u8> {
        if offset >= self.region_len(region)? {
            return None;
        }
        match region {
            A7800MemoryRegion::Maria => Some(match offset {
                0x0c => 0x18, // DPPH
                0x10 => 0x00, // DPPL
                0x1c => 0x40, // CTRL
                _ => palette_code(offset),
            }),
            _ => Some((offset % 32).to_le_bytes()[0]),
        }
    }

    fn page(&self, page: A7800Page) -> Option<&dyn std::any::Any> {
        (page == A7800Page::DmaBudget).then_some(&self.dma as &dyn std::any::Any)
    }
}

fn palette_code(index: usize) -> u8 {
    if index.is_multiple_of(4) {
        0x02
    } else {
        (index * 7).to_le_bytes()[0]
    }
}

fn picture_pixels() -> impl Iterator<Item = u32> {
    (0..96).flat_map(|y| {
        (0..320).map(move |x| {
            let color = match (x, y) {
                (0..=319, 80..=95) => 1,
                (24..=295, 64..=79) if (x / 16) % 2 == 0 => 2,
                (144..=175, 36..=55) if y >= 40 || (152..=167).contains(&x) => 3,
                _ => 0,
            };
            COLORS[color]
        })
    })
}

impl Probe for Board {
    fn cpus(&self) -> &[DebugCpu] {
        &[DebugCpu {
            source: SALLY,
            name: "SALLY",
            address_digits: 4,
            space: BUS,
            ram_start: 0x1800,
        }]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(BUS, "CPU bus")]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        (space == BUS).then_some(0x1_0000)
    }

    fn location(&self, _: SourceId) -> Result<Location, DebugError> {
        Ok(Location {
            pc: u32::from(PC),
            bytes: PROGRAM[0].1.into(),
            complete: true,
            label: None,
        })
    }

    fn listing(&self, _: SourceId, pc: u32, rows: usize) -> Result<Vec<ListingLine>, DebugError> {
        Ok(PROGRAM
            .iter()
            .filter(|&&(address, _, _)| u32::from(address) >= pc)
            .take(rows)
            .map(|&(pc, bytes, mnemonic)| ListingLine {
                pc: u32::from(pc),
                bytes: bytes.into(),
                label: None,
                text: mnemonic.into(),
                target: None,
            })
            .collect())
    }

    fn peek(&self, space: AddressSpace, at: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let len = u64::try_from(out.len()).expect("gallery read fits in the CPU address space");
        if space != BUS || at.saturating_add(len) > 0x1_0000 {
            return Err(DebugError::InvalidTarget);
        }
        for (i, byte) in out.iter_mut().enumerate() {
            let address = at + u64::try_from(i).unwrap();
            *byte = PROGRAM
                .iter()
                .find_map(|&(pc, bytes, _)| {
                    let offset = usize::try_from(address.checked_sub(u64::from(pc))?).ok()?;
                    bytes.get(offset).copied()
                })
                .unwrap_or(0);
        }
        Ok(())
    }

    fn registers(&self, _: SourceId) -> Result<Vec<Register>, DebugError> {
        Ok([
            ("PC", u64::from(PC), 16),
            ("A", 0x40, 8),
            ("X", 0x08, 8),
            ("Y", 0, 8),
            ("SP", 0xfd, 8),
            ("P", 0x24, 8),
        ]
        .map(|(name, value, bits)| Register { name, value, bits })
        .into())
    }

    fn a7800(&self) -> Option<&dyn A7800Probe> {
        Some(self)
    }

    fn a7800_cpu_bus(&self) -> Option<A7800CpuBusView> {
        let row = |at, event| A7800CpuBusRow { at, event };
        Some(A7800CpuBusView {
            since: 1024,
            dropped: 0,
            bus: vec![
                row(
                    1024,
                    A7800CpuBusEvent::Grant {
                        address: 0x8000,
                        write: false,
                        bank: Some(0),
                    },
                ),
                row(
                    1028,
                    A7800CpuBusEvent::Strobe {
                        address: 0x8000,
                        value: 0xa9,
                        write: false,
                    },
                ),
                row(
                    1040,
                    A7800CpuBusEvent::Hold {
                        address: 0x8001,
                        until: 1140,
                        reason: A7800CpuWait::Halt,
                    },
                ),
                row(
                    1050,
                    A7800CpuBusEvent::MariaRead {
                        address: DL,
                        ordinal: 1,
                        value: 0x00,
                    },
                ),
                row(1140, A7800CpuBusEvent::MariaRelease),
            ],
            instructions: PROGRAM
                .iter()
                .enumerate()
                .map(|(index, &(pc, bytes, text))| A7800FetchedInstruction {
                    at: 1024 + u64::try_from(index).unwrap() * 128,
                    pc,
                    bytes: std::array::from_fn(|i| {
                        bytes.get(i).map(|&value| A7800FetchedByte {
                            value,
                            bank: Some(0),
                            payload_offset: Some(usize::from(pc - PC) + i),
                        })
                    }),
                    disassembly: Some(text.into()),
                })
                .collect(),
        })
    }

    fn a7800_display_list(&self) -> Option<A7800DisplayListView> {
        Some(A7800DisplayListView {
            width: 320,
            top_line: 16,
            pixels: picture_pixels()
                .map(|pixel| {
                    let [_, r, g, b] = pixel.to_be_bytes();
                    Some([r, g, b])
                })
                .collect(),
            zones: vec![A7800DisplayZone {
                dll: DLL,
                list: DL,
                height: 8,
                dli: true,
                hole_16: false,
                hole_8: false,
            }],
            rows: (0..96)
                .map(|y| {
                    let active = (40..48).contains(&y);
                    A7800DisplayRow {
                        zone: active.then_some(0),
                        owners: (0..160)
                            .map(|x| (active && (72..88).contains(&x)).then_some(0))
                            .collect(),
                        objects: if active {
                            vec![A7800DisplayObject {
                                header: DL,
                                source: GRAPHICS,
                                palette: 0,
                                width: 4,
                                x: 72,
                                long: false,
                                write_mode: false,
                                indirect: false,
                                read_mode: 0,
                                preview: vec![Some(3); 32],
                            }]
                        } else {
                            vec![]
                        },
                    }
                })
                .collect(),
        })
    }

    fn a7800_graphics(&self, _: &A7800GraphicsRequest) -> Result<A7800GraphicsView, DebugError> {
        let line_ram: Vec<u8> = (0..320_u16)
            .map(|x| ((x / 10) % 4).to_le_bytes()[0])
            .collect();
        Ok(A7800GraphicsView {
            capturing: true,
            colours: std::array::from_fn(palette_code),
            rgb: (0..32).map(|i| COLORS[(i + i / 4) % 4]).collect(),
            line_rgb: line_ram
                .iter()
                .map(|&cell| COLORS[usize::from(cell)])
                .collect(),
            line_ram,
            frame: A7800Image {
                width: 320,
                height: 96,
                pixels: picture_pixels().collect(),
            },
            ..A7800GraphicsView::default()
        })
    }

    fn a7800_memory_cdl(&self) -> Option<(A7800Cdl, usize)> {
        Some((
            BTreeMap::from([
                (0, A7800CdlFlags::CPU_OPCODE),
                (1, A7800CdlFlags::CPU_OPERAND),
                (2, A7800CdlFlags::CPU_OPCODE),
                (3, A7800CdlFlags::CPU_OPERAND),
                (0x1000, A7800CdlFlags::MARIA_GRAPHICS),
                (0x4000, A7800CdlFlags::CPU_DATA),
            ]),
            0,
        ))
    }

    fn a7800_audio(&self) -> Result<A7800AudioView, DebugError> {
        Ok(A7800AudioView {
            tia: A2600Sound {
                channels: [
                    A2600Channel {
                        control: 4,
                        frequency: 15,
                        volume: 8,
                        output: true,
                        ..A2600Channel::default()
                    },
                    A2600Channel {
                        control: 8,
                        frequency: 6,
                        volume: 4,
                        ..A2600Channel::default()
                    },
                ],
                stems: [8, 0],
                shift_millihertz: 31_399_000,
                ..A2600Sound::default()
            },
            pokey: [
                Some(A7800PokeyAudio {
                    audctl: 0,
                    audf: [64, 127, 33, 7],
                    audc: [0xa8, 0xa4, 0x85, 0],
                    counters: [24, 63, 18, 3],
                    stems: [8, 4, 5, 0],
                    pitch_millihertz: [Some(487_637), Some(247_627), None, None],
                }),
                None,
            ],
            xm_pokey: None,
            ym2151: Some(A7800Ym2151Audio {
                channels: std::array::from_fn(|i| A7800Ym2151Channel {
                    routing: if i < 2 { 0xc7 } else { 0 },
                    key_code: if i == 0 { 0x4a } else { 0x51 },
                    key_fraction: 0,
                    key_on: [i < 2; 4],
                }),
                timers: [96, 512],
                status: 0,
                stereo: [320, -288],
            }),
            bupchip: None,
            mix: A7800AudioMix::default(),
        })
    }

    fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

struct Workspace {
    gallery: Gallery,
    debugger: Debugger,
    board: Board,
}

impl Workspace {
    fn frame(&mut self, events: impl IntoIterator<Item = UiEvent>, see: bool) -> State {
        let mut view = self.debugger.view_request().capture(&self.board);
        self.debugger.accept_tools(&mut view);
        if see {
            self.gallery.see();
        }
        self.gallery.page(events, |ui| {
            ui.ctx().set_theme(Theme::Dark);
            self.debugger.show(ui, &view);
        })
    }

    fn open(&mut self, from: &State, label: &str) -> State {
        self.frame([click(from, label)], false);
        self.frame([], true)
    }
}

#[test]
fn debugger_workspace() {
    let mut workspace = Workspace {
        gallery: gallery(),
        debugger: Debugger::default(),
        board: Board::new(),
    };
    workspace.frame([], false);
    let cpu = workspace.frame([], true);
    save(&cpu, "a7800-debug-cpu", &["SALLY", "LDA #$40", "STA $3C"]);

    let bus = workspace.open(&cpu, "CPU and bus");
    save(
        &bus,
        "a7800-debug-bus",
        &["Bus events", "HALT holds $8001", "MARIA releases the bus"],
    );
    let instructions = workspace.open(&bus, "Instructions");
    save(
        &instructions,
        "a7800-debug-disassembly",
        &["Instructions", "LDA #$40", "JMP $8004"],
    );

    let display = workspace.open(&instructions, "MARIA display list");
    save(
        &display,
        "a7800-debug-display-list",
        &["DLL $1800", "Raster lines", "Objects"],
    );

    let graphics = workspace.open(&display, "Graphics");
    let palettes = workspace.open(&graphics, "Palettes");
    save(&palettes, "a7800-debug-palettes", &["BACKGRND", "P7"]);
    let lines = workspace.open(&palettes, "Line buffers");
    save(
        &lines,
        "a7800-debug-line-ram",
        &["0 · On screen", "1 · Being built"],
    );

    let dma = workspace.open(&lines, "DMA budget / events");
    let timeline = workspace.open(&dma, "Event grid");
    save(
        &timeline,
        "a7800-debug-dma",
        &[
            "Event grid",
            "Line × reference tick within the line",
            "Bank registers $8000",
        ],
    );

    let memory = workspace.open(&timeline, "Atari 7800 memory");
    save(
        &memory,
        "a7800-debug-memory",
        &["Console RAM and mirrors", "Code / data"],
    );
    let regions = workspace.open(&memory, "Console RAM and mirrors");
    let registers = workspace.open(&regions, "MARIA registers");
    save(
        &registers,
        "a7800-debug-maria-registers",
        &["MARIA registers", "40"],
    );
    let cdl = workspace.open(&registers, "Code / data");
    save(&cdl, "a7800-debug-cdl", &["01 CPU opcode", "00:1000  40"]);

    let audio = workspace.open(&cdl, "7800 audio");
    save(
        &audio,
        "a7800-debug-audio",
        &["TIA", "POKEY 1", "YM2151", "AUDCTL $00", "Key on"],
    );
}
