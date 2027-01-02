// SPDX-License-Identifier: MPL-2.0
//! F10c's headless shell journey, through the bridge and reference painter.
//! `TOP_UI_DUMP=<dir>` writes each painted frame there as raw RGBA, named
//! `<test>-<tick>-<width>x<height>.rgba`, for a reviewer to look at.
#[allow(dead_code)]
#[path = "../../top-core/tests/support/mod.rs"]
mod fixture;

use std::{num::NonZeroU64, time::Duration};

use top_core::{Board, MdFileTools};
use top_gfx::{
    FrameParams, GfxBackend, PresentRequest, ReadTarget, Rect, SourceRef, SurfaceConfig, Vsync,
    reference::Reference,
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, FrameRef, PcmBatch,
    PixelFormat, Ratio, RunControl, RunOutcome, SourceId, VideoOut,
};
use top_session::{DacProfile, DacTable, NativeSession, SlotInfo};
use top_ui::{
    CursorIcon, Key, Modifiers, Painter, UiBridge, UiEvent, UiInput,
    accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate},
    game_list::GameId,
    shell::{
        Audience, AudioBand, AudioState, BoardReading, BoardSource, ConsoleReading, ConsoleSwitch,
        GameVideo, GuestCard, Hotkey, KeyboardShortcut, Notice, ReservedShortcut, RunningGame,
        SAVE_NEEDS_PICTURE, SAVE_NEEDS_PICTURE_IN_PICKER, SLOT_COUNT, SavedSlot, Shell,
        ShellCommand, ShellModel, ShellOutput, SlotNumber, SlotThumbnail, SpeedBand, SpeedReading,
    },
};

const SIZE: [u32; 2] = [1000, 520];
const EMPTY: [Option<SavedSlot<'_>>; SLOT_COUNT] = [None; SLOT_COUNT];

#[derive(Default)]
struct UiScript {
    bridge: UiBridge,
    painter: Painter,
    backend: Reference,
    shell: Shell,
    tick: u32,
    surface: Option<([u32; 2], f32)>,
}

struct State {
    tree: TreeUpdate,
    output: ShellOutput,
    pixels: Vec<u8>,
    uploaded_preview: Option<Vec<[u8; 4]>>,
    repaint_after: Duration,
    cursor_icon: CursorIcon,
    clipboard: Option<String>,
}

impl State {
    fn find(&self, role: Role, name: &str) -> Option<(NodeId, &Node)> {
        self.tree.nodes.iter().find_map(|(id, node)| {
            (node.role() == role && (node.label() == Some(name) || node.value() == Some(name)))
                .then_some((*id, node))
        })
    }

    fn node(&self, role: Role, name: &str) -> (NodeId, &Node) {
        self.find(role, name).unwrap_or_else(|| {
            panic!(
                "missing {role:?} {name:?}: {:?}",
                self.tree
                    .nodes
                    .iter()
                    .map(|(_, node)| (node.role(), node.label(), node.value()))
                    .collect::<Vec<_>>()
            )
        })
    }

    fn text(&self, text: &str) {
        self.node(Role::Label, text);
    }

    fn no_text(&self, text: &str) {
        assert!(self.find(Role::Label, text).is_none(), "{text}");
    }

    fn click(&self, name: &str) -> UiEvent {
        let (id, node) = [
            Role::Button,
            Role::MenuItem,
            Role::MenuItemCheckBox,
            Role::CheckBox,
        ]
        .into_iter()
        .find_map(|role| self.find(role, name))
        .unwrap_or_else(|| self.node(Role::Button, name));
        assert!(node.supports_action(Action::Click), "{name}");
        UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }
}

impl UiScript {
    #[allow(clippy::large_types_passed_by_value)] // Test driver mirrors the shell’s by-value model.
    fn frame(&mut self, model: ShellModel<'_>, events: impl IntoIterator<Item = UiEvent>) -> State {
        self.frame_with(model, events, |_| {})
    }

    /// A pass that also draws `extra` after the shell, as a host draws a
    /// debugger or settings window in the same context.
    #[allow(clippy::large_types_passed_by_value)] // Test driver mirrors the shell’s by-value model.
    fn frame_with(
        &mut self,
        model: ShellModel<'_>,
        events: impl IntoIterator<Item = UiEvent>,
        mut extra: impl FnMut(&mut egui::Ui),
    ) -> State {
        self.tick += 1;
        let (size, scale) = self.surface.unwrap_or((SIZE, 1.25));
        let mut output = ShellOutput::default();
        let frame = self.bridge.run(
            UiInput {
                size,
                scale,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            events,
            |ui| {
                let pass = self.shell.show(ui, model);
                output.game_only = pass.game_only;
                output.video_rect = pass.video_rect;
                output.compare_rect = pass.compare_rect;
                output.game_rect = pass.game_rect;
                output.rewind_held = pass.rewind_held;
                output.fast_forward_held = pass.fast_forward_held;
                output.settings_opener = pass.settings_opener;
                output.commands.extend(pass.commands);
                extra(ui);
            },
        );
        let (w, h) = SlotInfo::THUMBNAIL_SIZE;
        let uploaded_preview = frame.textures.set.values().flatten().find_map(|delta| {
            let egui::ImageData::Color(image) = &delta.image;
            (image.size == [w, h])
                .then(|| image.pixels.iter().map(egui::Color32::to_array).collect())
        });
        if self.tick == 1 {
            self.backend
                .configure_surface(&SurfaceConfig { size })
                .unwrap();
        }
        let mut target = self.backend.begin_frame().unwrap();
        if let Some(dst) = output.video_rect {
            let video = model.game.unwrap().video.unwrap();
            let picture = FrameRef {
                pixels: &0x001d_485bu32.to_ne_bytes(),
                width: 1,
                height: 1,
                pitch: 4,
                format: PixelFormat::Xrgb8888,
                aspect: video.aspect,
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
                &frame.meshes,
                |msg| panic!("{msg}"),
            )
            .unwrap();
        self.backend
            .end_frame(target, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut pixels = vec![0; (size[0] * size[1] * 4) as usize];
        self.backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        if let Ok(dir) = std::env::var("TOP_UI_DUMP") {
            let test = std::thread::current().name().unwrap_or("frame").to_owned();
            let name = format!("{dir}/{test}-{:02}-{}x{}.rgba", self.tick, size[0], size[1]);
            std::fs::write(name, &pixels).unwrap();
        }
        State {
            tree: frame.accessibility.unwrap(),
            output,
            pixels,
            uploaded_preview,
            repaint_after: frame.repaint_after,
            cursor_icon: frame.cursor_icon,
            clipboard: frame.clipboard,
        }
    }

    #[allow(clippy::large_types_passed_by_value)] // Test driver mirrors the shell’s by-value model.
    fn press(&mut self, model: ShellModel<'_>, key: Key) -> State {
        self.frame(model, [key_event(key, true), key_event(key, false)])
    }

    #[allow(clippy::large_types_passed_by_value)] // Test driver mirrors the shell’s by-value model.
    fn open_picker(&mut self, model: ShellModel<'_>) -> State {
        let state = self.frame(model, []);
        self.frame(model, [state.click("Game")]);
        let menu = self.frame(model, []);
        let click = self.frame(model, [menu.click("State slots…")]);
        let settled = self.frame(model, []);
        State {
            uploaded_preview: click.uploaded_preview.or(settled.uploaded_preview),
            ..settled
        }
    }
}

fn key_event(key: Key, pressed: bool) -> UiEvent {
    UiEvent::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn slot(number: u8) -> SlotNumber {
    SlotNumber::new(number).unwrap()
}

fn running<'a>(slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT]) -> ShellModel<'a> {
    ShellModel {
        game: Some(RunningGame {
            id: GameId(14),
            paused: false,
            slot_ready: true,
            debug_stop: false,
            video: Some(GameVideo {
                aspect: Ratio {
                    numerator: 4,
                    denominator: NonZeroU64::new(3).unwrap(),
                },
                native_height: 144,
            }),
            slots,
        }),
        // The full command set: the Player view's gate has its own tests.
        audience: Audience::Developer,
        ..Default::default()
    }
}

#[test]
fn fullscreen_picture_and_overlay() {
    let mut script = UiScript {
        surface: Some(([960, 540], 1.25)),
        ..Default::default()
    };
    let windowed = running(&EMPTY);
    let frame = script.frame(windowed, []);
    frame.node(Role::Button, "Game");
    frame.node(Role::Button, "Fullscreen");
    frame.text("Slot 1");
    assert!(frame.output.video_rect.unwrap().height < 540);
    // Escape over the game opens the quick menu (UX-A4).
    assert_eq!(
        script.press(windowed, Key::Escape).output.commands,
        [ShellCommand::OpenQuickMenu]
    );

    let mut fullscreen = ShellModel {
        fullscreen: true,
        ..windowed
    };
    let frame = script.frame(fullscreen, []);
    assert!(frame.find(Role::Button, "Game").is_none());
    assert!(frame.find(Role::Button, "Fullscreen").is_none());
    frame.no_text("Slot 1");
    let fitted = Rect {
        x: 120,
        y: 0,
        width: 720,
        height: 540,
    };
    assert_eq!(frame.output.video_rect, Some(fitted));
    let area = frame.output.game_rect.unwrap();
    assert_eq!((area.x, area.width, area.height + area.y), (0, 960, 540));
    assert_eq!(&frame.pixels[..4], &[0, 0, 0, 255]);
    assert_ne!(&frame.pixels[120 * 4..121 * 4], &[0, 0, 0, 255]);

    let frame = script.frame(fullscreen, [UiEvent::PointerMoved([12., 1.])]);
    frame.node(Role::Button, "Game");
    frame.node(Role::Button, "Pause");
    frame.no_text("Slot 1");
    assert_eq!(frame.output.video_rect, Some(fitted));
    let toolbar_pixel = 75 * 960 * 4;
    assert_ne!(&frame.pixels[toolbar_pixel..][..4], &[0, 0, 0, 255]);
    let frame = script.frame(fullscreen, [UiEvent::PointerMoved([12., 48.])]);
    frame.node(Role::Button, "Game");
    let exit = script.frame(fullscreen, [frame.click("Fullscreen")]);
    assert_eq!(exit.output.commands, [ShellCommand::ToggleFullscreen]);

    script.frame(fullscreen, [exit.click("Game")]);
    let menu = script.frame(fullscreen, [UiEvent::PointerMoved([12., 140.])]);
    let (pause_item, _) = menu.node(Role::MenuItem, "Pause");
    let pause = script.frame(
        fullscreen,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: pause_item,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    assert_eq!(pause.output.commands, [ShellCommand::TogglePause]);
    assert_eq!(pause.output.video_rect, Some(fitted));

    let frame = script.frame(fullscreen, [UiEvent::PointerMoved([12., 300.])]);
    assert!(frame.find(Role::Button, "Game").is_none());
    assert!(frame.find(Role::Button, "Fullscreen").is_none());
    assert_eq!(frame.output.video_rect, Some(fitted));

    fullscreen.integer_scaling = true;
    fullscreen.notice = Some(Notice {
        reveal_screenshot: false,
        copy_path: None,
        message: "Saved state",
        until: 1.,
    });
    let frame = script.frame(fullscreen, []);
    assert_eq!(
        frame.output.video_rect,
        Some(Rect {
            x: 192,
            y: 54,
            width: 576,
            height: 432
        })
    );
    frame.text("Saved state");
    frame.no_text("Slot 1");
    script.tick += 61;
    script.frame(fullscreen, []).no_text("Saved state");
    // Escape never leaves fullscreen while a game runs: it opens the quick
    // menu, and F11 leaves (UX-A4).
    let menu = script.press(fullscreen, Key::Escape);
    assert_eq!(menu.output.commands, [ShellCommand::OpenQuickMenu]);
    let exit = script.press(fullscreen, Key::F11);
    assert_eq!(exit.output.commands, [ShellCommand::ToggleFullscreen]);
    script.frame(windowed, []).text("Slot 1");
}

#[test]
fn fullscreen_overlay_supports_playback_controls() {
    use egui::PointerButton;
    let mut script = UiScript {
        surface: Some((SIZE, 1.)),
        ..Default::default()
    };
    let mut model = running(&EMPTY);
    model.fullscreen = true;
    model.status.rewind_fields = 1;
    let hidden = script.frame(model, [key_event(Key::Space, true)]);
    assert!(hidden.output.fast_forward_held);
    assert!(hidden.find(Role::Button, "Fast-forward").is_none());
    let overlay = script.frame(
        model,
        [
            key_event(Key::Space, false),
            UiEvent::PointerMoved([12., 1.]),
        ],
    );
    assert!(!overlay.output.fast_forward_held);
    let toggled = script.frame(model, [overlay.click("Fast-forward")]);
    assert_eq!(toggled.output.commands, [ShellCommand::ToggleFastForward]);

    let bounds = toggled.node(Role::Button, "Rewind").1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let pos = [
        f64::midpoint(bounds.x0, bounds.x1) as f32,
        f64::midpoint(bounds.y0, bounds.y1) as f32,
    ];
    let pointer = |pos, pressed| UiEvent::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    assert!(
        script
            .frame(model, [UiEvent::PointerMoved(pos), pointer(pos, true)])
            .output
            .rewind_held
    );
    let outside = [pos[0], pos[1] + 180.];
    assert!(
        script
            .frame(model, [UiEvent::PointerMoved(outside)])
            .output
            .rewind_held
    );
    let released = script.frame(model, [pointer(outside, false)]);
    assert!(!released.output.rewind_held);
    assert!(released.output.commands.is_empty());
    assert!(released.find(Role::Button, "Rewind").is_none());
}

#[test]
fn fullscreen_cursor_follows_mouse_activity() {
    let mut script = UiScript::default();
    let fullscreen = ShellModel {
        fullscreen: true,
        ..running(&EMPTY)
    };
    let frame = script.frame(fullscreen, []);
    assert_ne!(frame.cursor_icon, CursorIcon::None);
    assert!(frame.repaint_after <= Duration::from_secs(2));
    script.tick += 121;
    assert_eq!(script.frame(fullscreen, []).cursor_icon, CursorIcon::None);
    let frame = script.frame(fullscreen, [UiEvent::PointerMoved([240., 240.])]);
    assert_ne!(frame.cursor_icon, CursorIcon::None);
    script.tick += 121;
    assert_eq!(script.frame(fullscreen, []).cursor_icon, CursorIcon::None);
    assert_ne!(
        script.frame(running(&EMPTY), []).cursor_icon,
        CursorIcon::None
    );
}

/// Open the Game menu of the fullscreen overlay, and leave it open.
#[allow(clippy::large_types_passed_by_value)] // Test driver mirrors the shell’s by-value model.
fn open_fullscreen_menu(script: &mut UiScript, model: ShellModel<'_>) {
    script.frame(model, []);
    let overlay = script.frame(model, [UiEvent::PointerMoved([12., 1.])]);
    script.frame(model, [overlay.click("Game")]);
    script.frame(model, []).node(Role::MenuItem, "Open game…");
}

#[test]
fn fullscreen_cursor_stays_while_a_menu_or_dialog_is_open() {
    let fullscreen = ShellModel {
        fullscreen: true,
        ..running(&EMPTY)
    };
    let mut script = UiScript::default();
    open_fullscreen_menu(&mut script, fullscreen);
    script.tick += 121;
    assert_ne!(script.frame(fullscreen, []).cursor_icon, CursorIcon::None);
    // Escape closes the menu; two idle seconds later the cursor hides.
    script.press(fullscreen, Key::Escape);
    let closed = script.frame(fullscreen, []);
    assert!(closed.find(Role::MenuItem, "Open game…").is_none());
    assert_ne!(closed.cursor_icon, CursorIcon::None);
    script.tick += 121;
    assert_eq!(script.frame(fullscreen, []).cursor_icon, CursorIcon::None);

    // The command palette shows it on the pass that opens the palette.
    assert_ne!(
        script.frame(fullscreen, palette_events()).cursor_icon,
        CursorIcon::None
    );
    script.press(fullscreen, Key::Escape);

    // A dialog the host draws keeps it too.
    let dialog = ShellModel {
        host_overlay: true,
        ..fullscreen
    };
    script.frame(dialog, []);
    script.tick += 121;
    assert_ne!(script.frame(dialog, []).cursor_icon, CursorIcon::None);
}

/// Issue 235: with no game there is nothing for the bars to cover, and a
/// pad has no pointer to bring to the top edge. Fullscreen keeps the bars
/// then, with no pointer anywhere, and hides them again over a game.
#[test]
fn fullscreen_without_a_game_keeps_the_bars() {
    let mut script = UiScript::default();
    let idle = ShellModel {
        fullscreen: true,
        ..Default::default()
    };
    script.frame(idle, []);
    let frame = script.frame(idle, []);
    for menu in ["Game", "Settings", "View", "Tools", "Help"] {
        frame.node(Role::Button, menu);
    }
    // East on a pad is Escape, and still leaves fullscreen.
    assert_eq!(
        script.press(idle, Key::Escape).output.commands,
        [ShellCommand::ToggleFullscreen]
    );

    let playing = ShellModel {
        fullscreen: true,
        ..running(&EMPTY)
    };
    script.frame(playing, []);
    let frame = script.frame(playing, []);
    assert!(frame.find(Role::Button, "Game").is_none());
}

#[test]
fn escape_closes_a_menu_before_it_leaves_fullscreen() {
    let model = ShellModel {
        fullscreen: true,
        ..Default::default()
    };
    let mut script = UiScript::default();
    open_fullscreen_menu(&mut script, model);
    assert!(
        script.press(model, Key::Escape).output.commands.is_empty(),
        "the open menu takes Escape"
    );
    let closed = script.frame(model, []);
    assert!(closed.find(Role::MenuItem, "Open game…").is_none());
    assert_eq!(
        script.press(model, Key::Escape).output.commands,
        [ShellCommand::ToggleFullscreen]
    );
}

#[test]
fn library_game_and_osd() {
    let mut script = UiScript::default();
    let idle = script.frame(ShellModel::default(), []);
    // The Player view's idle bar counts the library (UX-A3).
    idle.text("No games");
    idle.no_text("Ready");
    idle.no_text("Slot 1");
    idle.text("Add a folder with your games");
    for menu in ["Game", "Settings", "View", "Tools", "Help"] {
        idle.node(Role::Button, menu);
    }
    // The default view is Player: no Debug menu.
    assert!(idle.find(Role::Button, "Debug").is_none());
    assert!(idle.output.video_rect.is_none());
    assert!(
        script
            .press(ShellModel::default(), Key::Space)
            .output
            .commands
            .is_empty()
    );

    let mut model = running(&EMPTY);
    let mut waiting = model;
    waiting.game.as_mut().unwrap().video = None;
    let state = script.frame(waiting, []);
    state.text("Waiting for the first frame…");
    state.text("Speed …");
    assert!(state.output.video_rect.is_none());

    model.integer_scaling = true;
    model.status.video_backend = Some("OpenGL");
    model.status.speed = Some(SpeedReading {
        ratio: 1.,
        band: SpeedBand::Full,
    });
    model.status.audio = Some(AudioState {
        band: AudioBand::Dynamic,
        muted: false,
    });
    let play = script.frame(model, []);
    play.no_text("Add a folder with your games");
    play.text("Speed 100 %");
    play.text("Video OpenGL");
    play.text("Audio on");
    play.text("Slot 1");
    assert_eq!(
        play.output.video_rect,
        Some(Rect {
            x: 308,
            y: play.output.video_rect.unwrap().y,
            width: 384,
            height: 288
        })
    );

    model.integer_scaling = false;
    model.status.speed = Some(SpeedReading {
        ratio: 0.94,
        band: SpeedBand::Slow,
    });
    model.status.audio.as_mut().unwrap().band = AudioBand::PitchChanging;
    let slow = script.frame(model, []);
    slow.text("Speed 94 %");
    slow.text("Audio slowed");
    let fitted = slow.output.video_rect.unwrap();
    assert!(fitted.height > 288 && (fitted.width * 3).abs_diff(fitted.height * 4) <= 2);
    assert_ne!(play.pixels, slow.pixels);
    let center = ((SIZE[0] * (SIZE[1] / 2) + SIZE[0] / 2) * 4) as usize;
    assert_eq!(slow.pixels[center..center + 4], [0x1d, 0x48, 0x5b, 255]);

    model.status.speed = Some(SpeedReading {
        ratio: 1.,
        band: SpeedBand::Full,
    });
    model.status.audio.as_mut().unwrap().band = AudioBand::Recovering;
    let recovering = script.frame(model, []);
    recovering.text("Speed 100 %");
    recovering.text("Audio recovering");
    recovering.no_text("Audio slowed");

    let until = f64::from(script.tick + 5) / 60.;
    model.notice = Some(Notice {
        reveal_screenshot: false,
        copy_path: None,
        message: "Screenshot saved.",
        until,
    });
    let notice = script.frame(model, []);
    notice.text("Screenshot saved.");
    assert!(notice.repaint_after <= Duration::from_millis(67));
    script.tick += 5;
    script.frame(model, []).no_text("Screenshot saved.");
}

#[test]
fn enabled_hacks_only_show_after_firing() {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0x00c0_001c, 0x0040, true);
    fixture::emit(&mut rom, &[0x60fe]);
    let system = fixture::machine(Board::EARLY_NTSC, &rom, 1);
    let mut session = NativeSession::new(system);
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    let enabled = session.integrity().hacks;
    assert!(enabled.iter().any(|key| key == "HACK-0009"));
    let unfired: Vec<_> =
        top_session::fired_video_hack_titles(session.fired_video_hacks()).collect();
    model.status.fired_hacks = &unfired;
    let initial = script.frame(model, []);
    initial.no_text("Accuracy workaround");
    initial.no_text("Accuracy workarounds");

    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sinks,
        effects: &mut Sinks,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ),
        RunOutcome::FrameDone,
    );
    assert_eq!(session.integrity().hacks, enabled);
    let fired: Vec<_> = top_session::fired_video_hack_titles(session.fired_video_hacks()).collect();
    assert!(fired.contains(&("HACK-0009", "MD1 debug layer forcing")));
    assert!(!fired.iter().any(|(id, _)| *id == "HACK-0006"));
    model.status.fired_hacks = &fired;
    let running = script.frame(model, []);
    let label = if fired.len() == 1 {
        "Accuracy workaround"
    } else {
        "Accuracy workarounds"
    };
    assert!(
        running
            .node(Role::Label, label)
            .1
            .description()
            .unwrap()
            .contains("HACK-0009 MD1 debug layer forcing")
    );
}

#[test]
fn status_chips_update_independently() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.status.audio = Some(AudioState {
        band: AudioBand::PitchChanging,
        muted: false,
    });
    script.frame(model, []).text("Audio slowed");
    model.status.audio.as_mut().unwrap().muted = true;
    script.frame(model, []).text("Audio muted");
    model.status.audio = Some(AudioState {
        band: AudioBand::Dynamic,
        muted: true,
    });
    script.frame(model, []).text("Audio muted");

    model.status.speed = Some(SpeedReading {
        ratio: 0.81,
        band: SpeedBand::Slow,
    });
    model.status.audio = Some(AudioState {
        band: AudioBand::PitchChanging,
        muted: false,
    });
    model.status.video_backend = Some("SDL");
    model.status.video_fallback = true;
    model.status.save_failures = 1;
    model.status.debugger_armed = true;
    model.status.integrity = true;
    model.status.fired_hacks = &[("HACK-0004", "Mid-line display transition")];
    let degraded = script.frame(model, []);
    for text in [
        "Speed 81 %",
        "Audio slowed",
        "Video SDL (fallback)",
        "Save RAM: 1 failed write",
        "DBG",
        "Integrity mode",
        "Accuracy workaround",
    ] {
        degraded.text(text);
    }
    model.status.save_failures = 3;
    script.frame(model, []).text("Save RAM: 3 failed writes");
    model.status.save_failures = 0;
    model.status.integrity = false;
    model.status.debugger_armed = false;
    model.status.fired_hacks = &[];
    model.game.as_mut().unwrap().paused = true;
    let recovered = script.frame(model, []);
    recovered.text("Paused");
    for text in [
        "Speed 81 %",
        "Save RAM: 1 failed write",
        "Save RAM: 3 failed writes",
        "DBG",
        "Integrity mode",
        "Accuracy workaround",
    ] {
        recovered.no_text(text);
    }
}

#[test]
fn all_default_hotkeys_emit_their_commands_and_can_be_rebound() {
    let mut script = UiScript::default();
    let mut slots = EMPTY;
    slots[0] = Some(SavedSlot {
        label: "Start",
        saved: None,
        field: 0,
        thumbnail: None,
    });
    let mut model = running(&slots);
    assert!(script.press(model, Key::Period).output.commands.is_empty());
    assert!(script.press(model, Key::F10).output.commands.is_empty());
    assert!(script.press(model, Key::Comma).output.commands.is_empty());
    model.status.rewind_fields = 1;
    model.game.as_mut().unwrap().paused = true;
    assert!(script.press(model, Key::Tab).output.commands.is_empty());
    for (key, command) in [
        (Key::F11, ShellCommand::ToggleFullscreen),
        (Key::P, ShellCommand::TogglePause),
        (Key::Period, ShellCommand::AdvanceFrame),
        (Key::Comma, ShellCommand::RewindField),
        (Key::F1, ShellCommand::LoadSlot(slot(1))),
        (Key::F2, ShellCommand::SaveSlot(slot(1))),
        (Key::F3, ShellCommand::SelectSlot(slot(10))),
        (Key::F4, ShellCommand::SelectSlot(slot(1))),
        (Key::F5, ShellCommand::Continue),
        (Key::F10, ShellCommand::StepInstruction),
        (Key::F12, ShellCommand::Screenshot),
    ] {
        assert_eq!(script.press(model, key).output.commands, [command]);
    }
    model.status.integrity = true;
    assert!(script.press(model, Key::F1).output.commands.is_empty());
    assert!(script.press(model, Key::Comma).output.commands.is_empty());
    assert!(script.press(model, Key::F10).output.commands.is_empty());
    assert_eq!(
        script.press(model, Key::F2).output.commands,
        [ShellCommand::SaveSlot(slot(1))]
    );
    let f2 = KeyboardShortcut::new(Modifiers::NONE, Key::F2);
    assert_eq!(script.shell.hotkeys.action(f2), Some(Hotkey::SaveSlot));
    assert_eq!(
        script.shell.hotkeys.bind(Hotkey::Screenshot, Some(f2)),
        Ok(Some(Hotkey::SaveSlot))
    );
    assert_eq!(script.shell.hotkeys.binding(Hotkey::SaveSlot), None);
    assert_eq!(script.shell.hotkeys.action(f2), Some(Hotkey::Screenshot));
    assert!(script.press(model, Key::F12).output.commands.is_empty());
    assert_eq!(
        script.press(model, Key::F2).output.commands,
        [ShellCommand::Screenshot]
    );
    let first = script.frame(model, [key_event(Key::F2, true)]);
    assert_eq!(first.output.commands, [ShellCommand::Screenshot]);
    assert!(
        script
            .frame(model, [key_event(Key::F2, true)])
            .output
            .commands
            .is_empty()
    );
    script.frame(model, [key_event(Key::F2, false)]);
}

struct Sinks;
impl AudioSink for Sinks {
    fn push(&mut self, _: PcmBatch<'_>) {}
}
impl EffectSink for Sinks {
    fn stage(&mut self, _: Effect) {}
}

fn f3b_slot() -> (Vec<u8>, MdFileTools) {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0x00c0_0004, 0x8144, true);
    fixture::emit(&mut rom, &[0x60fe]); // Spin until the first field completes.
    let system = fixture::machine(Board::EARLY_NTSC, &rom, 1);
    let tools = system.file_tools(2).unwrap();
    let mut session = NativeSession::new(system);
    session.set_dac_profile(DacProfile {
        id: "test-thumbnail/1",
        tables: &[DacTable {
            source: SourceId(0),
            colour_bits: 9,
            rgb: &[0x002f_719a; 512],
        }],
    });
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: false,
                audio_never_needed: true,
                phase: ExecutionPhase::Retained
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut Sinks,
                effects: &mut Sinks
            }
        ),
        RunOutcome::FrameDone
    );
    (session.save_slot("First field").unwrap(), tools)
}

#[test]
fn slot_picker_draws_f3b_thmb_and_returns_keyboard_focus() {
    let (file, mut tools) = f3b_slot();
    let mut chunks = tools.session_chunks(&file).unwrap();
    let rgb = chunks
        .find(|chunk| chunk.key.tag == *b"THMB")
        .unwrap()
        .payload;
    assert!(rgb.as_chunks::<3>().0.contains(&[0x2f, 0x71, 0x9a]));
    let (width, height) = SlotInfo::THUMBNAIL_SIZE;
    let thumbnail = SlotThumbnail::from_rgb([width, height], rgb).unwrap();
    let expected: Vec<_> = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[r, g, b]| [r, g, b, 255])
        .collect();

    let mut script = UiScript::default();
    let empty = script.open_picker(running(&EMPTY));
    empty.text("No saved states yet.");
    empty.text("No preview");
    let (id, _) = empty.node(Role::Button, "Slot 1 · Empty");
    assert_eq!(empty.tree.focus, id);
    assert!(empty.uploaded_preview.is_none());
    assert!(
        script
            .press(running(&EMPTY), Key::F2)
            .output
            .commands
            .is_empty()
    );
    script.press(running(&EMPTY), Key::Escape);
    script.frame(running(&EMPTY), []);
    let dismissed = script.frame(running(&EMPTY), []);
    assert_eq!(dismissed.tree.focus, dismissed.node(Role::Button, "Game").0);

    let mut slots = EMPTY;
    slots[1] = Some(SavedSlot {
        label: "First field",
        saved: Some("2026-12-04 14:03"),
        field: 0,
        thumbnail: Some(thumbnail),
    });
    let model = running(&slots);
    script.open_picker(model);
    let selected = script.press(model, Key::ArrowDown);
    assert_eq!(
        selected.output.commands,
        [ShellCommand::SelectSlot(slot(2))]
    );
    assert_eq!(
        selected.tree.focus,
        selected.node(Role::Button, "Slot 2 · Saved").0
    );
    selected.text("First field");
    selected.text("Field 0");
    assert_eq!(
        selected.uploaded_preview.as_deref(),
        Some(expected.as_slice())
    );
    selected.node(Role::Image, "Saved game thumbnail");
    let preview = script.frame(model, []);
    assert!(preview.uploaded_preview.is_none());
    assert!(
        preview
            .pixels
            .as_chunks::<4>()
            .0
            .contains(&[0x2f, 0x71, 0x9a, 255])
    );
    let load = script.frame(model, [preview.click("Load")]);
    assert_eq!(load.output.commands, [ShellCommand::LoadSlot(slot(2))]);
    script.frame(model, []);
    let restored = script.frame(model, []);
    assert_eq!(restored.tree.focus, restored.node(Role::Button, "Game").0);
    let reopened = script.open_picker(model);
    assert_eq!(
        reopened.tree.focus,
        reopened.node(Role::Button, "Slot 2 · Saved").0
    );
    reopened.text("Saved 2026-12-04 14:03");
}

#[test]
fn saving_over_a_saved_slot_asks_first() {
    let mut slots = EMPTY;
    slots[1] = Some(SavedSlot {
        label: "",
        saved: None,
        field: 0,
        thumbnail: None,
    });
    let model = running(&slots);
    let mut script = UiScript::default();
    script.open_picker(model);
    script.press(model, Key::ArrowDown);
    let reopened = script.frame(model, []);

    // The focus goes to Cancel.
    let asked = script.frame(model, [reopened.click("Save")]);
    assert!(asked.output.commands.is_empty());
    let asked = script.frame(model, []);
    asked.text("Slot 2 already holds a save. Replace it?");
    assert_eq!(asked.tree.focus, asked.node(Role::Button, "Cancel").0);
    let kept = script.frame(model, [asked.click("Cancel")]);
    assert!(kept.output.commands.is_empty());
    let kept = script.frame(model, []);
    kept.no_text("Slot 2 already holds a save. Replace it?");
    assert_eq!(kept.tree.focus, kept.node(Role::Button, "Save").0);
    script.frame(model, [kept.click("Save")]);
    let asked = script.frame(model, []);
    assert_eq!(
        script
            .frame(model, [asked.click("Replace")])
            .output
            .commands,
        [ShellCommand::SaveSlot(slot(2))]
    );

    // A question about slot 2 does not follow the selection to slot 1.
    script.frame(model, []);
    script.frame(model, []);
    let reopened = script.open_picker(model);
    script.frame(model, [reopened.click("Save")]);
    let asked = script.frame(model, []);
    asked.node(Role::Button, "Replace");
    let mut commands = script
        .frame(model, [asked.click("Slot 1 · Empty")])
        .output
        .commands;
    let moved = script.frame(model, []);
    commands.extend(moved.output.commands.iter().copied());
    assert_eq!(commands, [ShellCommand::SelectSlot(slot(1))]);
    // Coming back to slot 2 does not bring the old question back.
    script.frame(model, [moved.click("Slot 2 · Saved")]);
    let back = script.frame(model, []);
    back.no_text("Slot 2 already holds a save. Replace it?");
    back.node(Role::Button, "Save");
    script.frame(model, [back.click("Slot 1 · Empty")]);
    let moved = script.frame(model, []);
    moved.no_text("Slot 2 already holds a save. Replace it?");
    // An empty slot saves at once.
    let settled = script.frame(model, []);
    assert_eq!(
        script.frame(model, [settled.click("Save")]).output.commands,
        [ShellCommand::SaveSlot(slot(1))]
    );
}

#[test]
fn slot_picker_semantics() {
    let mut slots = EMPTY;
    slots[1] = Some(SavedSlot {
        label: "",
        saved: None,
        field: 7,
        thumbnail: None,
    });
    let model = running(&slots);
    let mut script = UiScript::default();
    let picker = script.open_picker(model);
    let (_, dialog) = picker.node(Role::Dialog, "State slots");
    assert!(dialog.is_modal());
    let dialogs = picker.tree.nodes.iter();
    assert_eq!(dialogs.filter(|(_, n)| n.role() == Role::Dialog).count(), 1);
    let (_, first) = picker.node(Role::Button, "Slot 1 · Empty");
    assert_eq!(first.is_selected(), Some(true));
    let (_, second) = picker.node(Role::Button, "Slot 2 · Saved");
    assert_eq!(second.is_selected(), Some(false));
    // Rows align on the left, whatever the width of their number.
    let left = |name| picker.node(Role::Button, name).1.bounds().unwrap().x0;
    let rows = ["Slot 1 · Empty", "Slot 9 · Empty", "Slot 10 · Empty"];
    assert!(
        rows.iter()
            .all(|row| (left(row) - left(rows[0])).abs() < 0.5)
    );

    // Integrity mode refuses loads here as F1 does (Q49); saves stay.
    let mut locked = model;
    locked.status.integrity = true;
    let down = script.press(locked, Key::ArrowDown);
    assert_eq!(down.output.commands, [ShellCommand::SelectSlot(slot(2))]);
    let locked_state = script.frame(locked, []);
    assert!(locked_state.node(Role::Button, "Load").1.is_disabled());
    assert!(!locked_state.node(Role::Button, "Save").1.is_disabled());
    let open = script.frame(model, []);
    assert!(!open.node(Role::Button, "Load").1.is_disabled());
}

/// A slot needs a completed picture, so the session refuses a save at a
/// stop inside a field and right after a load. The picker showed the
/// refusal as "Command refused: State(Invalid)" (reference 334), and the first fix
/// blamed the cut, which is wrong after a load (reference 337). Save is disabled in
/// the picker and the menu, each with the reason; the save key still
/// reaches the host, which says it (Q89).
#[test]
fn save_waits_for_a_completed_picture() {
    let model = running(&EMPTY);
    let mut inside = model;
    let game = inside.game.as_mut().unwrap();
    game.paused = true;
    game.slot_ready = false;
    // A debugger stop inside a field (UX-A3: the only refusal left).
    game.debug_stop = true;
    let mut script = UiScript::default();
    let picker = script.open_picker(inside);
    let (_, save) = picker.node(Role::Button, "Save");
    assert!(save.is_disabled());
    assert_eq!(save.description(), Some(SAVE_NEEDS_PICTURE_IN_PICKER));
    picker.text(SAVE_NEEDS_PICTURE_IN_PICKER);
    picker.no_text("Choose a slot and save the current state.");
    for copy in [SAVE_NEEDS_PICTURE, SAVE_NEEDS_PICTURE_IN_PICKER] {
        assert!(copy.contains("completed picture") && copy.contains("Advance frame"));
        assert!(!copy.contains("not at the end"));
    }
    let clicked = script.frame(inside, [picker.click("Save")]);
    assert!(clicked.output.commands.is_empty());

    // At a completed picture the same picker saves, and asks to.
    let ready = script.frame(model, []);
    let (_, save) = ready.node(Role::Button, "Save");
    assert!(!save.is_disabled());
    ready.no_text(SAVE_NEEDS_PICTURE_IN_PICKER);
    ready.text("Choose a slot and save the current state.");
    assert_eq!(
        script.frame(model, [ready.click("Save")]).output.commands,
        [ShellCommand::SaveSlot(slot(1))]
    );

    // The Game menu's item is disabled with the reason.
    let mut script = UiScript::default();
    let shown = script.frame(inside, []);
    script.frame(inside, [shown.click("Game")]);
    let menu = script.frame(inside, []);
    let (_, item) = menu.node(Role::MenuItem, "Save state");
    assert!(item.is_disabled());
    assert_eq!(item.description(), Some(SAVE_NEEDS_PICTURE));
    script.press(inside, Key::Escape);
    script.frame(inside, []);
    // The save key still reaches the host, which explains.
    assert_eq!(
        script.press(inside, Key::F2).output.commands,
        [ShellCommand::SaveSlot(slot(1))]
    );
    let shown = script.frame(model, []);
    script.frame(model, [shown.click("Game")]);
    let menu = script.frame(model, []);
    let (_, item) = menu.node(Role::MenuItem, "Save state");
    assert!(!item.is_disabled());
    assert_eq!(item.description(), Some("Slot 1"));
}

/// The colour a chip's text is painted in: the candidate with the most
/// pixels inside the chip's bounds.
fn tone(state: &State, text: &str) -> &'static str {
    let tones = top_ui::design::DARK;
    let candidates = [
        ("quiet", tones.muted),
        ("primary", tones.accent_text),
        ("warning", tones.warning_text),
        ("error", tones.danger_text),
    ];
    let bounds = state.node(Role::Label, text).1.bounds().unwrap();
    assert!(
        bounds.y1 * 1.25 <= f64::from(SIZE[1]),
        "{text} is off screen"
    );
    let scale = 1.25;
    let mut counts = [0; 4];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    for y in (bounds.y0 * scale) as u32..(bounds.y1 * scale) as u32 {
        for x in (bounds.x0 * scale) as u32..(bounds.x1 * scale) as u32 {
            let at = ((y * SIZE[0] + x) * 4) as usize;
            let pixel = &state.pixels[at..at + 3];
            for (count, (_, colour)) in counts.iter_mut().zip(candidates) {
                if pixel
                    .iter()
                    .zip(&colour.to_array()[..3])
                    .all(|(a, b)| a.abs_diff(*b) <= 4)
                {
                    *count += 1;
                }
            }
        }
    }
    let best = (0..4).max_by_key(|&i| counts[i]).unwrap();
    assert!(counts[best] > 0, "{text}: no text pixels");
    candidates[best].0
}

#[test]
fn chips_say_how_serious_they_are() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.status.video_backend = Some("OpenGL");
    model.status.speed = Some(SpeedReading {
        ratio: 0.996,
        band: SpeedBand::Full,
    });
    model.status.audio = Some(AudioState {
        band: AudioBand::Dynamic,
        muted: false,
    });
    let healthy = script.frame(model, []);
    for text in ["Speed 100 %", "Video OpenGL", "Audio on", "Slot 1"] {
        assert_eq!(tone(&healthy, text), "quiet", "{text}");
    }
    let (_, speed) = healthy.node(Role::Label, "Speed 100 %");
    assert_eq!(speed.description(), Some("Running at 100 %, full speed."));

    model.status.speed = Some(SpeedReading {
        ratio: 0.94,
        band: SpeedBand::Slow,
    });
    model.status.audio = Some(AudioState {
        band: AudioBand::PitchChanging,
        muted: false,
    });
    model.status.video_fallback = true;
    let slow = script.frame(model, []);
    for text in ["Speed 94 %", "Audio slowed", "Video OpenGL (fallback)"] {
        assert_eq!(tone(&slow, text), "warning", "{text}");
    }
    assert_eq!(
        slow.node(Role::Label, "Audio slowed").1.description(),
        Some("Audio is slowed to match, so it sounds lower.")
    );

    model.status.speed = Some(SpeedReading {
        ratio: 0.5,
        band: SpeedBand::Slow,
    });
    model.status.audio = Some(AudioState {
        band: AudioBand::PitchChanging,
        muted: false,
    });
    model.status.save_failures = 2;
    model.status.video_backend = Some("OpenGL ES 3.0 (llvmpipe, software)");
    // Each chip follows its own field: integrity alone is no DBG, and
    // the armed debugger alone is no integrity mode.
    model.status.integrity = true;
    let integrity = script.frame(model, []);
    integrity.text("Integrity mode");
    integrity.no_text("DBG");
    model.status.integrity = false;
    model.status.debugger_armed = true;
    let armed = script.frame(model, []);
    armed.text("DBG");
    armed.no_text("Integrity mode");
    model.status.integrity = true;
    model.status.fired_hacks = &[
        ("HACK-0004", "Mid-line display transition"),
        ("HACK-0006", "Odd sprite cache write"),
    ];
    let degraded = script.frame(model, []);
    for (text, expected) in [
        ("Speed 50 %", "warning"),
        ("Audio slowed", "warning"),
        ("Save RAM: 2 failed writes", "error"),
        ("Integrity mode", "primary"),
        ("DBG", "warning"),
        ("Accuracy workarounds", "quiet"),
        ("Slot 1", "quiet"),
    ] {
        assert_eq!(tone(&degraded, text), expected, "{text}");
    }
    assert_eq!(
        degraded
            .node(Role::Label, "Accuracy workarounds")
            .1
            .description(),
        Some(
            "The emulator used approximations for behavior that still needs to be measured on real hardware. HACK-0004 Mid-line display transition, HACK-0006 Odd sprite cache write."
        )
    );
    // Every chip stays on screen: they wrap, never scroll away.
    for (_, node) in &degraded.tree.nodes {
        if node.role() == Role::Label
            && let Some(bounds) = node.bounds()
        {
            assert!(bounds.x1 * 1.25 <= f64::from(SIZE[0]), "{:?}", node.value());
            assert!(bounds.y1 * 1.25 <= f64::from(SIZE[1]), "{:?}", node.value());
        }
    }

    model.status.audio = Some(AudioState {
        band: AudioBand::Dynamic,
        muted: true,
    });
    model.game.as_mut().unwrap().paused = true;
    let paused = script.frame(model, []);
    assert_eq!(tone(&paused, "Paused"), "primary");
    assert_eq!(tone(&paused, "Audio muted"), "quiet");
}

#[test]
fn hotkeys_leave_text_fields_and_menus_alone() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.game.as_mut().unwrap().paused = true;
    let mut text = String::new();
    let field = egui::Id::unique("break at");
    let mut draw = |ui: &mut egui::Ui| {
        egui::Window::new("Debugger").show(ui.ctx(), |ui| {
            let edit = ui.add(egui::TextEdit::singleline(&mut text).id(field));
            if !edit.has_focus() && edit.id == field {
                edit.request_focus();
            }
        });
    };
    script.frame_with(model, [], &mut draw);
    let typed = script.frame_with(
        model,
        [
            key_event(Key::Space, true),
            UiEvent::Commit(" ".into()),
            key_event(Key::Space, false),
            key_event(Key::Backspace, true),
            key_event(Key::Backspace, false),
            key_event(Key::P, true),
            UiEvent::Commit("p".into()),
            key_event(Key::P, false),
            key_event(Key::F10, true),
            key_event(Key::F10, false),
        ],
        &mut draw,
    );
    assert!(typed.output.commands.is_empty());
    assert_eq!(text, "p");
    assert!(!typed.output.fast_forward_held);
    assert!(!typed.output.rewind_held);

    // So does a modal over the shell, such as the settings window (F10b).
    let mut cover = |ui: &mut egui::Ui| {
        egui::Modal::new(egui::Id::unique("settings")).show(ui.ctx(), |ui| ui.label("Settings"));
    };
    script.frame_with(model, [], &mut cover);
    let covered = script.frame_with(
        model,
        [key_event(Key::F12, true), key_event(Key::F12, false)],
        &mut cover,
    );
    assert!(covered.output.commands.is_empty());
    // egui keeps the modal layer for one pass after the modal goes.
    script.frame(model, []);
    assert_eq!(
        script.press(model, Key::F12).output.commands,
        [ShellCommand::Screenshot]
    );

    // An open menu takes the keys too.
    let state = script.frame(model, []);
    script.frame(model, [state.click("Game")]);
    assert!(script.press(model, Key::F12).output.commands.is_empty());
}

/// The review's case (reference 342): with a running game, a controller reached the
/// game while the Game menu was open or a text field had focus. The
/// shell says it owns the input then, and the host routes the pad to it.
#[test]
fn the_shell_owns_input_while_a_menu_picker_or_field_holds_it() {
    let mut script = UiScript::default();
    let model = running(&EMPTY);
    let state = script.frame(model, []);
    assert!(!script.shell.owns_input(&script.bridge));
    script.frame(model, [state.click("Game")]);
    script.frame(model, []);
    assert!(script.shell.owns_input(&script.bridge), "Game menu");
    script.press(model, Key::Escape);
    script.frame(model, []);
    assert!(!script.shell.owns_input(&script.bridge));

    script.open_picker(model);
    assert!(script.shell.owns_input(&script.bridge), "slot picker");
    script.press(model, Key::Escape);
    script.frame(model, []);
    assert!(!script.shell.owns_input(&script.bridge));

    let mut text = String::new();
    let field = egui::Id::unique("break at");
    let mut draw = |ui: &mut egui::Ui| {
        egui::Window::new("Debugger").show(ui.ctx(), |ui| {
            let edit = ui.add(egui::TextEdit::singleline(&mut text).id(field));
            if !edit.has_focus() && edit.id == field {
                edit.request_focus();
            }
        });
    };
    script.frame_with(model, [], &mut draw);
    script.frame_with(model, [], &mut draw);
    assert!(script.shell.owns_input(&script.bridge), "focused field");
}

#[test]
fn menus_name_their_items_and_keys() {
    let mut script = UiScript::default();
    let mut slots = EMPTY;
    slots[0] = Some(SavedSlot {
        label: "",
        saved: None,
        field: 0,
        thumbnail: None,
    });
    let mut model = running(&slots);
    let closed = script.frame(model, []);
    let (_, system) = closed.node(Role::Button, "Game");
    assert_eq!(system.is_expanded(), Some(false));
    assert!(system.has_popup().is_some());
    script.frame(model, [closed.click("Game")]);
    let open = script.frame(model, []);
    assert_eq!(open.node(Role::Button, "Game").1.is_expanded(), Some(true));
    // Reset has no default key (UX-A4): Tab stays focus traversal.
    assert_eq!(
        open.node(Role::MenuItem, "Reset").1.keyboard_shortcut(),
        None
    );
    for (name, key) in [
        ("Pause", "P"),
        ("Load state", "F1"),
        ("Save state", "F2"),
        ("Screenshot", "F12"),
    ] {
        let (_, item) = open.node(Role::MenuItem, name);
        assert_eq!(item.keyboard_shortcut(), Some(key), "{name}");
    }
    // Previous slot and Next slot are keys only (UX-A2, M5).
    for name in ["Previous slot", "Next slot"] {
        assert!(open.find(Role::MenuItem, name).is_none(), "{name}");
    }
    open.node(Role::MenuItem, "State slots…");
    open.node(Role::MenuItem, "Quit");

    model.game.as_mut().unwrap().paused = true;
    script.frame(model, []).node(Role::MenuItem, "Resume");
    script.press(model, Key::Escape);
    let state = script.frame(model, []);
    script.frame(model, [state.click("View")]);
    let view = script.frame(model, []);
    let (_, scaling) = view.node(Role::MenuItemCheckBox, "Integer scaling");
    assert_eq!(scaling.toggled(), Some(egui::accesskit::Toggled::False));
}

#[test]
fn osd_is_announced_politely() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.notice = Some(Notice {
        reveal_screenshot: false,
        copy_path: None,
        message: "Saved to slot 1.",
        until: 10.,
    });
    let state = script.frame(model, []);
    let (_, said) = state.node(Role::Label, "Saved to slot 1.");
    assert_eq!(said.live(), Some(egui::accesskit::Live::Polite));
    model.notice = None;
    let changed = script.press(model, Key::F4);
    assert_eq!(changed.output.commands, [ShellCommand::SelectSlot(slot(2))]);
    // The slot chip says it too, but only the OSD is a live region.
    let announced = changed.tree.nodes.iter().filter(|(_, node)| {
        node.value() == Some("Slot 2") && node.live() == Some(egui::accesskit::Live::Polite)
    });
    assert_eq!(announced.count(), 1);

    // The menu says which slot F1 and F2 act on.
    let state = script.frame(model, []);
    script.frame(model, [state.click("Game")]);
    let menu = script.frame(model, []);
    for name in ["Load state", "Save state"] {
        assert_eq!(
            menu.node(Role::MenuItem, name).1.description(),
            Some("Slot 2"),
            "{name}"
        );
    }
}

fn guest_card() -> GuestCard {
    use top_host_api::guest::{
        GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind,
    };
    let diagnostic = GuestDiagnostic {
        kind: GuestDiagnosticKind::MdDmaSourceWrap,
        cpu: GuestCpu::VdpDma,
        access: GuestAccess::Read,
        address: 0x01_fffe,
        at: 900,
        cause: None,
        detail: GuestDetail::None,
    };
    card_for(&diagnostic)
}

fn card_for(diagnostic: &top_host_api::guest::GuestDiagnostic) -> GuestCard {
    use top_host_api::guest::{self, PromptContext};

    let notice = guest::notice(diagnostic);
    GuestCard {
        title: notice.title.into(),
        body: notice.body,
        prompt: guest::prompt(
            diagnostic,
            &PromptContext {
                rom_sha1: None,
                symbol: &|_, _| None,
            },
        ),
    }
}

/// UX-A1 (plan §2.5 D1): a guest diagnostic never interrupts. The
/// Developer view shows a toast that leads to the card and Copy prompt; the
/// game keeps its input and nothing is modal.
#[test]
fn guest_diagnostic_toast_leads_to_the_prompt_without_a_modal() {
    use top_host_api::guest::{PLAYER_BODY, PLAYER_TITLE, PROMPT_OFFER};
    let mut script = UiScript::default();
    let model = running(&EMPTY);
    let card = guest_card();
    script.frame(model, []);
    script.shell.show_guest_diagnostic(GameId(14), card.clone());

    script.frame(model, []);
    let developer = script.frame(model, []);
    assert!(developer.find(Role::Dialog, PLAYER_TITLE).is_none());
    assert!(developer.find(Role::Dialog, &card.title).is_none());
    assert!(developer.find(Role::Button, "I'm a developer").is_none());
    developer.no_text(PLAYER_BODY);
    developer.text(&card.title);
    developer.text(&card.body);
    developer.text(PROMPT_OFFER);
    assert!(developer.output.commands.is_empty());
    // The game keeps the keyboard and the pad.
    assert!(!script.shell.owns_input(&script.bridge));
    assert_eq!(
        script.press(model, Key::P).output.commands,
        [ShellCommand::TogglePause]
    );

    let shown = script.frame(model, []);
    let copied = script.frame(model, [shown.click("Copy prompt")]);
    assert_eq!(copied.clipboard.as_deref(), Some(card.prompt.as_str()));
    assert!(copied.output.commands.is_empty());
    let confirmed = script.frame(model, []);
    confirmed.text("Copied");

    // Close hides the toast; the card stays for the game's Details.
    let closed = script.frame(model, [confirmed.click("Close")]);
    assert!(closed.output.commands.is_empty());
    script.frame(model, []).no_text(&card.body);
    assert_eq!(script.shell.guest_diagnostic(), Some((GameId(14), &card)));
    assert_eq!(
        script.shell.library.developer_notes(GameId(14)),
        std::slice::from_ref(&card)
    );

    // A new game never inherits the toast.
    script.shell.show_guest_diagnostic(GameId(14), card.clone());
    let mut other = running(&EMPTY);
    other.game.as_mut().unwrap().id = GameId(15);
    script.frame(other, []);
    script.frame(other, []).no_text(&card.body);
    assert!(script.shell.guest_diagnostic().is_none());

    // A game's first diagnostic can arrive before the shell has drawn that
    // game: the toast waits for it instead of being dropped.
    script.shell.show_guest_diagnostic(GameId(16), card.clone());
    let mut next = running(&EMPTY);
    next.game.as_mut().unwrap().id = GameId(16);
    script.frame(next, []);
    script.frame(next, []).text(&card.body);
    assert!(!script.shell.owns_input(&script.bridge));

    // Turning diagnostics off forgets the card and its note.
    script.shell.clear_guest_diagnostic();
    assert!(script.shell.guest_diagnostic().is_none());
    assert!(script.shell.library.developer_notes(GameId(16)).is_empty());
}

#[test]
fn tdo_guest_fault_uses_the_nonmodal_notice_and_copies_the_formatted_prompt() {
    use top_host_api::guest::{
        GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind,
    };

    let card = card_for(&GuestDiagnostic {
        kind: GuestDiagnosticKind::TdoSportSerial,
        cpu: GuestCpu::Arm60,
        access: GuestAccess::Write,
        address: 0x0320_0000,
        at: 900,
        cause: None,
        detail: GuestDetail::TdoArm {
            pc: Some(0x0300_1234),
            value: 0,
        },
    });
    let mut script = UiScript::default();
    let model = running(&EMPTY);
    script.frame(model, []);
    script.shell.show_guest_diagnostic(GameId(14), card.clone());
    script.frame(model, []);
    let notice = script.frame(model, []);
    notice.text(&card.title);
    notice.text(&card.body);
    assert!(notice.find(Role::Dialog, &card.title).is_none());
    assert!(!script.shell.owns_input(&script.bridge));
    let copied = script.frame(model, [notice.click("Copy prompt")]);
    let prompt = copied.clipboard.as_deref().unwrap();
    assert_eq!(prompt, card.prompt);
    assert!(prompt.contains("I am developing a 3DO game."));
    assert!(prompt.contains("Rule: tdo-sport-serial"));
    assert!(prompt.contains("ARM60 instruction: $03001234"));
    assert!(prompt.contains("ARM60 write at $03200000"));
    assert!(copied.output.commands.is_empty());
}

/// UX-A1: the Player view draws nothing over the game for a guest
/// diagnostic. Its only trace is a quiet note in the game's Details.
#[test]
fn guest_diagnostic_is_a_quiet_note_in_the_player_view() {
    use top_host_api::guest::{PLAYER_BODY, PLAYER_TITLE, PROMPT_OFFER};
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.audience = Audience::Player;
    let id = model.game.unwrap().id;
    let card = guest_card();
    script.frame(model, []);
    script.shell.show_guest_diagnostic(id, card.clone());
    script.frame(model, []);
    let player = script.frame(model, []);
    assert!(player.find(Role::Dialog, PLAYER_TITLE).is_none());
    player.no_text(PLAYER_BODY);
    player.no_text(&card.title);
    player.no_text(&card.body);
    player.no_text(PROMPT_OFFER);
    assert!(player.find(Role::Button, "Copy prompt").is_none());
    assert!(!script.shell.owns_input(&script.bridge));
    assert_eq!(script.shell.library.developer_notes(id), [card]);
}

/// A diagnostic of a released game is a note in every view, the Developer
/// view included.
#[test]
fn guest_diagnostic_of_a_released_game_draws_no_toast() {
    let mut script = UiScript::default();
    let model = running(&EMPTY);
    let id = model.game.unwrap().id;
    let card = guest_card();
    script.frame(model, []);
    script.shell.note_guest_diagnostic(id, card.clone());
    script.frame(model, []);
    let developer = script.frame(model, []);
    developer.no_text(&card.title);
    assert!(developer.find(Role::Button, "Copy prompt").is_none());
    assert_eq!(script.shell.guest_diagnostic(), Some((id, &card)));
    assert_eq!(script.shell.library.developer_notes(id), [card]);
}

#[test]
fn rebinding_refuses_navigation_keys() {
    let mut script = UiScript::default();
    for key in [Key::Tab, Key::Escape] {
        let shortcut = KeyboardShortcut::new(Modifiers::NONE, key);
        assert_eq!(
            script
                .shell
                .hotkeys
                .bind(Hotkey::Screenshot, Some(shortcut)),
            Err(ReservedShortcut(shortcut))
        );
    }
    assert_eq!(
        script.shell.hotkeys.binding(Hotkey::Screenshot),
        Some(KeyboardShortcut::new(Modifiers::NONE, Key::F12))
    );
    // Rebinding an action to its own key displaces nothing.
    let f12 = KeyboardShortcut::new(Modifiers::NONE, Key::F12);
    assert_eq!(
        script.shell.hotkeys.bind(Hotkey::Screenshot, Some(f12)),
        Ok(None)
    );
    assert_eq!(
        script.shell.hotkeys.bind(Hotkey::Screenshot, None),
        Ok(None)
    );
    let model = running(&EMPTY);
    assert!(script.press(model, Key::F12).output.commands.is_empty());
}

#[test]
fn rewind_control_requires_history_and_respects_integrity() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    let closed = script.frame(model, []);
    // Frame stepping lives in the Developer view's Debug menu.
    script.frame(model, [closed.click("Debug")]);
    let menu = script.frame(model, []);
    assert!(
        menu.node(Role::MenuItem, "Rewind one field")
            .1
            .is_disabled()
    );

    model.status.rewind_fields = 1;
    model.status.integrity = true;
    let menu = script.frame(model, []);
    assert!(
        menu.node(Role::MenuItem, "Rewind one field")
            .1
            .is_disabled()
    );

    model.status.integrity = false;
    let menu = script.frame(model, []);
    assert!(
        !menu
            .node(Role::MenuItem, "Rewind one field")
            .1
            .is_disabled()
    );
    let reply = script.frame(model, [menu.click("Rewind one field")]);
    assert_eq!(reply.output.commands, [ShellCommand::RewindField]);
}

#[test]
fn adapter_view_shortcut_cycles_only_on_32x() {
    use top_host_api::S32xView;
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    script.frame(model, []);
    assert!(script.press(model, Key::F6).output.commands.is_empty());
    for view in S32xView::ALL {
        model.status.mars_view = Some(view);
        assert_eq!(
            script.press(model, Key::F6).output.commands,
            [ShellCommand::MarsView(view.next())]
        );
    }
}

#[test]
fn playback_hotkeys_hold_and_toggle_independently() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.status.rewind_fields = 4;
    script.frame(model, []);
    assert!(
        script
            .frame(model, [key_event(Key::Backspace, true)])
            .output
            .rewind_held
    );
    assert!(script.frame(model, []).output.rewind_held);
    assert!(
        !script
            .frame(model, [key_event(Key::Backspace, false)])
            .output
            .rewind_held
    );
    assert!(
        script
            .frame(model, [key_event(Key::Space, true)])
            .output
            .fast_forward_held
    );
    assert!(script.frame(model, []).output.fast_forward_held);
    assert!(
        !script
            .frame(model, [key_event(Key::Space, false)])
            .output
            .fast_forward_held
    );

    script
        .shell
        .hotkeys
        .bind(
            Hotkey::FastForwardToggle,
            Some(KeyboardShortcut::new(Modifiers::NONE, Key::F8)),
        )
        .unwrap();
    let out = script.frame(model, [key_event(Key::F8, true)]).output;
    assert_eq!(out.commands, [ShellCommand::ToggleFastForward]);
    assert!(!out.fast_forward_held);
    let repeat = UiEvent::Key {
        key: Key::F8,
        physical_key: None,
        pressed: true,
        repeat: true,
        modifiers: Modifiers::NONE,
    };
    assert!(script.frame(model, [repeat]).output.commands.is_empty());
    assert!(
        script
            .frame(model, [key_event(Key::F8, false)])
            .output
            .commands
            .is_empty()
    );
}

#[test]
fn playback_toolbar_shows_active_and_disabled_states() {
    use egui::{PointerButton, accesskit::Toggled};
    let mut script = UiScript {
        surface: Some((SIZE, 1.)),
        ..UiScript::default()
    };
    let mut model = running(&EMPTY);
    let shown = script.frame(model, []);
    assert!(shown.node(Role::Button, "Rewind").1.is_disabled());
    assert!(!shown.node(Role::Button, "Fast-forward").1.is_disabled());
    assert_eq!(
        shown.node(Role::Button, "Fast-forward").1.toggled(),
        Some(Toggled::False)
    );

    model.status.rewind_fields = 120;
    model.status.rewind_seconds = Some(2.);
    let shown = script.frame(model, []);
    shown.text("Rewind 2.0 s");
    let rewind = shown.node(Role::Button, "Rewind").1;
    assert!(!rewind.is_disabled());
    let bounds = rewind.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let pos = [
        f64::midpoint(bounds.x0, bounds.x1) as f32,
        f64::midpoint(bounds.y0, bounds.y1) as f32,
    ];
    let pointer = |pressed| UiEvent::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    assert!(
        script
            .frame(model, [UiEvent::PointerMoved(pos), pointer(true)])
            .output
            .rewind_held
    );
    model.status.rewind_fields = 0;
    model.status.rewinding = true;
    let active = script.frame(model, []);
    assert_eq!(
        active.node(Role::Button, "Rewind").1.toggled(),
        Some(Toggled::True)
    );
    assert!(active.output.rewind_held);
    let released = script.frame(model, [pointer(false)]).output;
    assert!(!released.rewind_held);
    assert!(released.commands.is_empty());

    model.status.rewinding = false;
    model.status.integrity = true;
    model.status.rewind_fields = 1;
    let shown = script.frame(model, []);
    assert!(shown.node(Role::Button, "Rewind").1.is_disabled());
    let toggled = script.frame(model, [shown.click("Fast-forward")]);
    assert_eq!(toggled.output.commands, [ShellCommand::ToggleFastForward]);
    model.status.fast_forward = Some(Some(4));
    let shown = script.frame(model, []);
    shown.text("FF ×4");
    assert_eq!(
        shown.node(Role::Button, "Fast-forward").1.toggled(),
        Some(Toggled::True)
    );

    // The library has nothing to rewind: the buttons are left out (UX-A3).
    let shown = script.frame(ShellModel::default(), []);
    assert!(shown.find(Role::Button, "Rewind").is_none());
    assert!(shown.find(Role::Button, "Fast-forward").is_none());
}

/// The board chip names the loader's provenance and is gone with no game.
#[test]
fn the_board_chip_says_who_chose_the_board() {
    let mut script = UiScript::default();
    for (source, label, detail, color) in [
        (
            BoardSource::Header,
            "Inferred from header",
            "inferred from the cartridge's header.",
            "quiet",
        ),
        (
            BoardSource::Explicit,
            "Explicit",
            "chosen in this game's settings.",
            "primary",
        ),
        (
            BoardSource::Exception,
            "Known exception",
            "matched a known board exception.",
            "quiet",
        ),
        (
            BoardSource::Unverified,
            "Unverified",
            "unverified board, using the ordinary header rules.",
            "warning",
        ),
        (
            BoardSource::SaveDisabled,
            "Saves disabled",
            "save hardware unknown — saves disabled.",
            "warning",
        ),
    ] {
        let mut model = running(&EMPTY);
        let board = BoardReading {
            short: "SSF",
            full: "SSF mapper, no save",
            source,
            console: None,
            tape: None,
            pocket: false,
            neogeo: None,
        };
        model.status.board = Some(&board);
        let name = format!("Board SSF · {label}");
        let rendered = script.frame(model, []);
        assert!(
            rendered
                .node(Role::Label, &name)
                .1
                .description()
                .unwrap()
                .ends_with(detail)
        );
        assert_eq!(tone(&rendered, &name), color);
        model.game = None;
        script.frame(model, []).no_text(&name);
    }
}

/// A preset the desktop turned off says why in the status bar, and View
/// has the command that turns it back on (review of reference 337).
#[test]
fn a_shader_turned_off_says_why_and_can_be_turned_back_on() {
    let mut model = running(&EMPTY);
    let mut script = UiScript::default();
    let shown = script.frame(model, []);
    shown.no_text("Shader off");
    script.frame(model, [shown.click("View")]);
    let menu = script.frame(model, []);
    // Only offered while the shader is off (UX-A2, M8).
    menu.node(Role::MenuItemCheckBox, "Toolbar");
    assert!(
        menu.find(Role::MenuItem, "Turn the shader back on")
            .is_none()
    );
    script.press(model, Key::Escape);
    script.frame(model, []);

    let reason = "The scale4x shader cannot keep up on the GPU.";
    model.status.shader_off = Some(reason);
    let shown = script.frame(model, []);
    let (_, chip) = shown.node(Role::Label, "Shader off");
    assert!(
        chip.description()
            .is_some_and(|said| said.starts_with(reason))
    );
    script.frame(model, [shown.click("View")]);
    let menu = script.frame(model, []);
    let (_, item) = menu.node(Role::MenuItem, "Turn the shader back on");
    assert!(!item.is_disabled());
    assert_eq!(
        script
            .frame(model, [menu.click("Turn the shader back on")])
            .output
            .commands,
        [ShellCommand::RetryShader]
    );
}

#[test]
fn toolbar_follows_the_session_and_selected_slot() {
    let assert_order = |state: &State, session: &str| {
        let mut previous = f64::NEG_INFINITY;
        for title in [
            "Open game",
            session,
            "Reset",
            "Stop",
            "Rewind",
            "Fast-forward",
        ] {
            let bounds = state.node(Role::Button, title).1.bounds().unwrap();
            assert!(bounds.x0 > previous, "{title} is out of order");
            previous = bounds.x0;
        }
    };
    let mut script = UiScript::default();
    let idle = script.frame(ShellModel::default(), []);
    idle.node(Role::Toolbar, "Emulator commands");
    // The library keeps only what it can use; the session's transport and
    // state are left out, not dimmed (UX-A3, F1).
    let mut previous = f64::NEG_INFINITY;
    for title in [
        "Open game",
        "Fullscreen",
        "Open game settings",
        "Open settings",
    ] {
        let bounds = idle.node(Role::Button, title).1.bounds().unwrap();
        assert!(bounds.x0 > previous, "{title} is out of order");
        previous = bounds.x0;
    }
    for title in ["Open game", "Fullscreen", "Open settings"] {
        assert!(!idle.node(Role::Button, title).1.is_disabled());
    }
    for title in [
        "Pause",
        "Resume",
        "Reset",
        "Stop",
        "Rewind",
        "Fast-forward",
        "Screenshot",
        "Load state",
        "Save state",
    ] {
        assert!(idle.find(Role::Button, title).is_none(), "{title}");
    }
    let mut model = running(&EMPTY);
    let play = script.frame(model, []);
    assert_order(&play, "Pause");
    assert!(!play.node(Role::Button, "Pause").1.is_disabled());
    assert!(!play.node(Role::Button, "Stop").1.is_disabled());
    assert!(play.find(Role::Button, "Resume").is_none());
    assert!(play.node(Role::Button, "Load state").1.is_disabled());
    for (name, command) in [
        ("Stop", ShellCommand::CloseGame),
        ("Reset", ShellCommand::Reset),
        ("Pause", ShellCommand::TogglePause),
        ("Screenshot", ShellCommand::Screenshot),
        ("Save state", ShellCommand::SaveSlot(slot(1))),
        ("Open game", ShellCommand::OpenGame),
        ("Fullscreen", ShellCommand::ToggleFullscreen),
        ("Open game settings", ShellCommand::OpenGameSettings),
        ("Open settings", ShellCommand::OpenSettings),
    ] {
        assert_eq!(
            script.frame(model, [play.click(name)]).output.commands,
            [command]
        );
    }
    model.game.as_mut().unwrap().paused = true;
    let user_paused = script.frame(model, []);
    assert!(!user_paused.node(Role::Button, "Save state").1.is_disabled());
    // A debugger can still stop inside a field, without a completed picture.
    let game = model.game.as_mut().unwrap();
    game.slot_ready = false;
    game.debug_stop = true;
    let paused = script.frame(model, []);
    assert_order(&paused, "Resume");
    assert!(paused.find(Role::Button, "Pause").is_none());
    assert!(!paused.node(Role::Button, "Resume").1.is_disabled());
    assert!(!paused.node(Role::Button, "Stop").1.is_disabled());
    let save = paused.node(Role::Button, "Save state").1;
    assert!(save.is_disabled());
    assert_eq!(save.description(), Some(SAVE_NEEDS_PICTURE));
    assert_eq!(
        script
            .frame(model, [paused.click("Resume")])
            .output
            .commands,
        [ShellCommand::Continue]
    );
    assert_eq!(
        script.frame(model, [paused.click("Stop")]).output.commands,
        [ShellCommand::CloseGame]
    );
}

#[test]
fn system_stop_uses_the_same_close_action_while_running_or_paused() {
    let mut idle = UiScript::default();
    let shown = idle.frame(ShellModel::default(), []);
    idle.frame(ShellModel::default(), [shown.click("Game")]);
    assert!(
        idle.frame(ShellModel::default(), [])
            .node(Role::MenuItem, "Stop")
            .1
            .is_disabled()
    );
    for paused in [false, true] {
        let mut script = UiScript::default();
        let mut model = running(&EMPTY);
        model.game.as_mut().unwrap().paused = paused;
        let shown = script.frame(model, []);
        script.frame(model, [shown.click("Game")]);
        let menu = script.frame(model, []);
        assert!(!menu.node(Role::MenuItem, "Stop").1.is_disabled());
        assert_eq!(
            script.frame(model, [menu.click("Stop")]).output.commands,
            [ShellCommand::CloseGame]
        );
    }
}

#[test]
fn refresh_library_from_toolbar_menu_and_shortcuts() {
    use top_ui::game_list::LibraryStatus;

    let mut script = UiScript::default();
    let idle = ShellModel::default();
    let state = script.frame(idle, []);
    // With no folder there is nothing to rescan.
    let refresh = state
        .node(Role::Button, "Refresh library and clear the search")
        .1;
    assert!(refresh.is_disabled());
    assert_eq!(refresh.description(), Some("Add a library folder first."));
    script.shell.library.set_status(LibraryStatus {
        folders: 1,
        scanning: false,
    });
    let state = script.frame(idle, []);
    let refresh = state
        .node(Role::Button, "Refresh library and clear the search")
        .1;
    assert!(!refresh.is_disabled());
    assert_eq!(
        script
            .frame(idle, [state.click("Refresh library and clear the search")])
            .output
            .commands,
        [ShellCommand::RefreshLibrary]
    );
    let state = script.press(idle, Key::F5);
    assert_eq!(state.output.commands, [ShellCommand::RefreshLibrary]);
    // Refresh belongs to the library controls, below the main toolbar.
    let toolbar = state
        .node(Role::Button, "Open settings")
        .1
        .bounds()
        .unwrap();
    let refresh = state
        .node(Role::Button, "Refresh library and clear the search")
        .1
        .bounds()
        .unwrap();
    assert!(refresh.y0 > toolbar.y1);
    assert!(toolbar.x1 <= 800.);
    script.frame(idle, [state.click("View")]);
    let menu = script.frame(idle, []);
    let shortcut = menu
        .node(Role::MenuItem, "Refresh library")
        .1
        .keyboard_shortcut()
        .unwrap();
    assert!(shortcut.contains("F5") && shortcut.ends_with('R'));
    assert_eq!(
        script
            .frame(idle, [menu.click("Refresh library")])
            .output
            .commands,
        [ShellCommand::RefreshLibrary]
    );
    let mut script = UiScript::default();
    script.shell.library.set_status(LibraryStatus {
        folders: 1,
        scanning: true,
    });
    let busy = script.press(idle, Key::F5);
    assert!(busy.output.commands.is_empty());
    let button = busy
        .node(Role::Button, "Refresh library and clear the search")
        .1;
    assert!(button.is_disabled());
    assert_eq!(button.description(), Some("Scanning library folders."));
    script.frame(idle, [busy.click("View")]);
    let menu = script.frame(idle, []);
    assert!(menu.node(Role::MenuItem, "Refresh library").1.is_disabled());
}

#[test]
fn library_shortcuts_leave_game_hotkeys_available() {
    let mut script = UiScript::default();
    let model = ShellModel {
        game: Some(RunningGame {
            id: GameId(1),
            paused: true,
            slot_ready: false,
            debug_stop: false,
            video: None,
            slots: &EMPTY,
        }),
        audience: Audience::Developer,
        ..Default::default()
    };
    assert_eq!(
        script.press(model, Key::F5).output.commands,
        [ShellCommand::Continue]
    );
    let r = |modifiers| {
        [true, false].map(|pressed| UiEvent::Key {
            key: Key::R,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
    };
    let command = top_ui::host_modifiers(
        if cfg!(target_os = "macos") {
            Modifiers::MAC_CMD
        } else {
            Modifiers::CTRL
        },
        cfg!(target_os = "macos"),
    );
    let refreshed = script.frame(model, r(command));
    assert_eq!(refreshed.output.commands, [ShellCommand::RefreshLibrary]);
    assert!(!refreshed.output.rewind_held);
    assert!(
        script
            .frame(model, [key_event(Key::Backspace, true)])
            .output
            .rewind_held
    );
    script.frame(model, [key_event(Key::Backspace, false)]);

    script
        .shell
        .hotkeys
        .bind(
            Hotkey::TogglePause,
            Some(KeyboardShortcut::new(command, Key::R)),
        )
        .unwrap();
    assert_eq!(
        script.frame(model, r(command)).output.commands,
        [ShellCommand::TogglePause]
    );
}

#[test]
fn view_menu_hides_and_restores_the_toolbar() {
    let model = ShellModel::default();
    let mut script = UiScript::default();
    for visible in [false, true] {
        let shell = script.frame(model, []);
        script.frame(model, [shell.click("View")]);
        let menu = script.frame(model, []);
        script.frame(model, [menu.click("Toolbar")]);
        let shell = script.frame(model, []);
        assert_eq!(
            shell.find(Role::Toolbar, "Emulator commands").is_some(),
            visible
        );
    }
}

fn populate_library(list: &mut top_ui::game_list::GameList) {
    use top_ui::game_list::{CartridgeDetails, Game, LibraryStatus};
    let cartridges = [
        (
            "Aurora Circuit",
            "AC-001",
            "Night Signal",
            Some(2024),
            "USA, Europe",
            2 << 20,
        ),
        (
            "Brass Harbor",
            "BH-002",
            "T-781",
            Some(1996),
            "Japan",
            3 << 20,
        ),
        (
            "Copperline Rally",
            "CR-010",
            "Copperline",
            Some(2025),
            "Japan, USA, Europe",
            4 << 20,
        ),
        (
            "Field Notes",
            "FN-003",
            "North Studio",
            Some(2023),
            "Europe",
            1 << 20,
        ),
        (
            "Glass Meridian",
            "GM-012",
            "T-024",
            Some(1994),
            "USA",
            5 << 19,
        ),
        (
            "Moon Garden",
            "MG-101",
            "Lunar Works",
            Some(2026),
            "Japan, USA",
            2 << 20,
        ),
        ("night-build", "", "", None, "", 76 << 10),
    ];
    list.set_status(LibraryStatus {
        folders: 1,
        ..Default::default()
    });
    let field = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    list.set_games(cartridges.into_iter().zip(0..).map(
        |((name, code, maker, year, region, bytes), id)| Game {
            id: GameId(id),
            title: name.into(),
            system: Some("Mega Drive".into()),
            catalogue_system: top_ui::game_list::System::MegaDrive,
            region: field(region),
            size_bytes: Some(bytes),
            details: CartridgeDetails {
                disc: None,
                header_name: None,
                archive: None,
                code: field(code),
                publisher: field(maker),
                year,
                ..CartridgeDetails::default()
            },
            date_added: None,
            favourite: false,
            last_played: None,
            sha1: None,
        },
    ));
}

#[test]
fn game_settings_opens_the_running_or_selected_game() {
    let mut script = UiScript::default();
    let idle = ShellModel::default();
    let first = script.frame(idle, []);
    let button = first.node(Role::Button, "Open game settings").1;
    assert!(button.is_disabled());
    assert_eq!(
        button.description(),
        Some("Start a game or select one in the library to change its settings.")
    );
    populate_library(&mut script.shell.library);
    let first = script.frame(idle, []);
    assert!(
        !first
            .node(Role::Button, "Open game settings")
            .1
            .is_disabled()
    );
    assert_eq!(
        script
            .frame(idle, [first.click("Open game settings")])
            .output
            .commands,
        [ShellCommand::OpenLibraryGameSettings(GameId(0))]
    );
    let first = script.frame(idle, []);
    let focus = UiEvent::Accessibility(ActionRequest {
        action: Action::Focus,
        target_tree: TreeId::ROOT,
        target_node: first.node(Role::Button, "Copperline Rally").0,
        data: None,
    });
    script.frame(idle, [focus]);
    let selected = script.frame(idle, []);
    let button = selected.node(Role::Button, "Open game settings").1;
    assert!(!button.is_disabled());
    // `populate_library` numbers the games in order: Copperline Rally is third.
    assert_eq!(
        script
            .frame(idle, [selected.click("Open game settings")])
            .output
            .commands,
        [ShellCommand::OpenLibraryGameSettings(GameId(2))]
    );
    // A running game wins over the library selection.
    let model = running(&EMPTY);
    let play = script.frame(model, []);
    assert_eq!(
        script
            .frame(model, [play.click("Open game settings")])
            .output
            .commands,
        [ShellCommand::OpenGameSettings]
    );
    let mut no_disc = running(&EMPTY);
    no_disc.status.no_disc = true;
    let state = script.frame(no_disc, []);
    let button = state.node(Role::Button, "Open game settings").1;
    assert!(button.is_disabled());
    assert_eq!(
        button.description(),
        Some("A player without a disc has no game settings.")
    );
}

/// Each named control lies inside the window and overlaps no other.
fn assert_apart(state: &State, controls: &[&str], width: u32) {
    let bounds = controls
        .iter()
        .map(|&name| {
            let bounds = state
                .tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() != Role::Window
                        && (node.label() == Some(name) || node.value() == Some(name))
                })
                .map_or_else(
                    || panic!("{name} at {width}"),
                    |(_, node)| node.bounds().unwrap(),
                );
            (name, bounds)
        })
        .collect::<Vec<_>>();
    for (index, &(name, rect)) in bounds.iter().enumerate() {
        assert!(
            rect.x1 <= f64::from(width) + 0.5,
            "{name} leaves a {width}-point window: {rect:?}"
        );
        for &(other, next) in &bounds[index + 1..] {
            assert!(
                rect.x1 <= next.x0
                    || next.x1 <= rect.x0
                    || rect.y1 <= next.y0
                    || next.y1 <= rect.y0,
                "{name} overlaps {other} at {width} points: {rect:?} {next:?}"
            );
        }
    }
}

#[test]
fn toolbar_and_library_controls_never_overlap_when_narrow() {
    use top_ui::game_list::LibraryStatus;

    // The window has no minimum size, so the narrowest widths are checked too.
    // The library's toolbar (UX-A3): no session commands without a game.
    let controls = [
        "Open game",
        "Fullscreen",
        "Open game settings",
        "Open settings",
        "Filter",
        "All Games, 7 games",
        "Recently played",
        "Filters",
        "7 games",
        "Refresh library and clear the search",
    ];
    for width in [560, 480, 400, 320] {
        for scanning in [false, true] {
            let mut script = UiScript {
                surface: Some(([width, 720], 1.)),
                ..Default::default()
            };
            populate_library(&mut script.shell.library);
            script.shell.library.set_status(LibraryStatus {
                folders: 1,
                scanning,
            });
            let model = ShellModel::default();
            script.frame(model, []);
            let state = script.frame(model, []);
            assert_apart(&state, &controls, width);
            // The reviewer's click: on Recently played, never a rescan.
            let recent = state.node(Role::Button, "Recently played").1;
            let rect = recent.bounds().unwrap();
            #[allow(clippy::cast_possible_truncation)]
            let pos = [
                f64::midpoint(rect.x0, rect.x1) as f32,
                f64::midpoint(rect.y0, rect.y1) as f32,
            ];
            let clicked = script.frame(
                model,
                [
                    UiEvent::PointerMoved(pos),
                    UiEvent::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                    UiEvent::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            assert!(
                !clicked
                    .output
                    .commands
                    .contains(&ShellCommand::RefreshLibrary),
                "{width}"
            );
        }
    }
}

#[test]
fn music_is_only_in_tools() {
    let mut script = UiScript::default();
    populate_library(&mut script.shell.library);
    // The music editor is a developer tool.
    let model = ShellModel {
        audience: Audience::Developer,
        ..Default::default()
    };
    let library = script.frame(model, []);
    assert!(library.find(Role::Button, "Music").is_none());
    script.frame(model, [library.click("Tools")]);
    let tools = script.frame(model, []);
    tools.node(Role::MenuItem, "Music");
    let opened = script.frame(model, [tools.click("Music")]);
    assert!(opened.output.commands.contains(&ShellCommand::OpenMusic));
}

#[test]
fn library_toolbar_and_cartridge_table() {
    let mut script = UiScript {
        surface: Some(([1152, 720], 1.)),
        ..Default::default()
    };
    script.shell.library.view.details_open = false;
    populate_library(&mut script.shell.library);
    let model = ShellModel::default();
    let first = script.frame(model, []);
    assert!(first.find(Role::Button, "System").is_some());
    assert!(first.find(Role::Button, "Type").is_none());
    assert!(first.find(Role::Button, "Header name").is_none());
    let focus = UiEvent::Accessibility(ActionRequest {
        action: Action::Focus,
        target_tree: TreeId::ROOT,
        target_node: first.node(Role::Button, "Copperline Rally").0,
        data: None,
    });
    script.frame(model, [focus]);
    let selected = script.frame(model, []);
    let (id, row) = selected.node(Role::Button, "Copperline Rally");
    assert_eq!(selected.tree.focus, id);
    assert!(
        row.description()
            .unwrap()
            .contains("Code: CR-010. Publisher: Copperline. Year: 2025.")
    );
    assert!(
        selected
            .node(Role::Button, "night-build")
            .1
            .description()
            .unwrap()
            .contains("0.07 MiB")
    );
    let size = selected.node(Role::Button, "Size").1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let pos = [(size.x0 + 8.) as f32, (size.y0 + 8.) as f32];
    let button = |pos, button, pressed| UiEvent::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    script.frame(
        model,
        [
            UiEvent::PointerMoved(pos),
            button(pos, egui::PointerButton::Secondary, true),
        ],
    );
    script.frame(model, [button(pos, egui::PointerButton::Secondary, false)]);
    script.tick += 20; // Let the menu finish fading in before capturing it.
    let menu = script.frame(model, []);
    assert!(menu.find(Role::CheckBox, "Header name").is_some());
    for removed in ["Code", "Publisher", "Year"] {
        assert!(first.find(Role::Button, removed).is_none());
        assert!(menu.find(Role::CheckBox, removed).is_none());
    }
    let checkbox = menu.node(Role::CheckBox, "Region").0;
    script.frame(
        model,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: checkbox,
            data: None,
        })],
    );
    script.press(model, Key::Escape);
    let hidden = script.frame(model, []);
    assert!(hidden.find(Role::Button, "Region").is_none());
    let title = hidden.node(Role::Button, "Title").1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let start = [(title.x1 - 1.) as f32, (title.y0 + 10.) as f32];
    let end = [start[0] + 41., start[1]];
    script.frame(
        model,
        [
            UiEvent::PointerMoved(start),
            button(start, egui::PointerButton::Primary, true),
        ],
    );
    script.frame(model, [UiEvent::PointerMoved(end)]);
    script.frame(model, [button(end, egui::PointerButton::Primary, false)]);
    let resized = script.frame(model, []);
    let bounds = resized.node(Role::Button, "Title").1.bounds().unwrap();
    assert!((bounds.x1 - title.x1 - 40.).abs() <= 1.);
    let size_sort = resized.click("Size");
    script.frame(model, [size_sort]);
    let sorted = script.frame(model, []);
    let top = |name| sorted.node(Role::Button, name).1.bounds().unwrap().y0;
    assert!(top("night-build") < top("Moon Garden"));
    assert!(top("Moon Garden") < top("Glass Meridian"));
    assert!(top("Glass Meridian") < top("Brass Harbor"));
    assert_eq!(
        sorted.node(Role::Button, "Size").1.sort_direction(),
        Some(egui::accesskit::SortDirection::Ascending)
    );
}

#[test]
fn gameplay_keys_do_not_navigate_or_activate_after_toolbar_click() {
    let mut script = UiScript {
        surface: Some((SIZE, 1.)),
        ..Default::default()
    };
    let model = running(&EMPTY);
    let shown = script.frame(model, []);
    let bounds = shown.node(Role::Button, "Reset").1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let pos = [
        f64::midpoint(bounds.x0, bounds.x1) as f32,
        f64::midpoint(bounds.y0, bounds.y1) as f32,
    ];
    let pointer = |pressed| UiEvent::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    script.frame(model, [UiEvent::PointerMoved(pos), pointer(true)]);
    let clicked = script.frame(model, [pointer(false)]);
    assert_eq!(clicked.output.commands, [ShellCommand::Reset]);
    let idle = script.frame(model, []);
    for key in [
        Key::Tab,
        Key::Space,
        Key::Enter,
        Key::Backspace,
        Key::ArrowUp,
        Key::ArrowDown,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::A,
    ] {
        let pressed = script.frame(model, [key_event(key, true)]);
        assert_eq!(pressed.tree.focus, idle.tree.focus, "{key:?}");
        // Tab is no hotkey (UX-A4): it reaches neither Reset nor focus.
        assert!(pressed.output.commands.is_empty(), "{key:?}");
        assert_eq!(pressed.output.fast_forward_held, key == Key::Space);
        assert_eq!(pressed.output.rewind_held, key == Key::Backspace);
        let released = script.frame(model, [key_event(key, false)]);
        assert!(!released.output.fast_forward_held && !released.output.rewind_held);
    }
}

#[test]
fn tab_navigates_a_dialog_over_a_running_game() {
    let mut script = UiScript::default();
    let model = running(&EMPTY);
    let mut first_pass = true;
    let mut dialog = |ui: &mut egui::Ui| {
        egui::Modal::new(egui::Id::unique("focus dialog")).show(ui.ctx(), |ui| {
            let first = ui.button("First");
            if first_pass {
                first.request_focus();
                first_pass = false;
            }
            let _ = ui.button("Second");
        });
    };
    script.frame_with(model, [], &mut dialog);
    let before = script.frame_with(model, [], &mut dialog);
    let after = script.frame_with(model, [key_event(Key::Tab, true)], &mut dialog);
    assert_ne!(before.tree.focus, after.tree.focus);
    assert!(after.output.commands.is_empty());
}

#[test]
fn atari_xegs_console_bar_has_the_console_keys_and_the_keyboard() {
    let mut script = UiScript {
        surface: Some((SIZE, 1.)),
        ..Default::default()
    };
    let board = BoardReading {
        short: "8K",
        full: "8 KB cartridge. From the cartridge header.",
        source: BoardSource::Header,
        console: Some(ConsoleReading::xegs(false)),
        tape: None,
        pocket: false,
        neogeo: None,
    };
    let mut model = running(&EMPTY);
    model.status.board = Some(&board);
    script.frame(model, []);
    let shown = script.frame(model, []);
    // The XEGS has no difficulty or TV type switches.
    assert!(shown.find(Role::Button, "Game Reset").is_none());
    for (label, command) in [
        ("Reset", ShellCommand::Reset),
        ("Start", ShellCommand::Console(ConsoleSwitch::Start)),
        ("Select", ShellCommand::Console(ConsoleSwitch::Select)),
        ("Option", ShellCommand::Console(ConsoleSwitch::Option)),
        ("On-screen keyboard", ShellCommand::ToggleKeypad),
    ] {
        let shown = script.frame(model, []);
        let clicked = script.frame(model, [shown.click(label)]);
        assert_eq!(clicked.output.commands, [command], "{label}");
    }
    let shown = script.frame(model, []);
    let clicked = script.frame(model, [shown.click("Keyboard")]);
    assert_eq!(clicked.output.commands, [ShellCommand::XegsKeyboard(true)]);
}

#[path = "support/vdp.rs"]
mod vdp_fixture;

#[test]
fn debug_menu_opens_only_the_32xcd_disc_debugger() {
    use top_ui::shell::{DiscKind, DiscReading};

    for (kind, expected) in [
        (DiscKind::MegaCd, &[][..]),
        (
            DiscKind::X32Cd { exact: false },
            &[ShellCommand::OpenDebugger][..],
        ),
        (
            DiscKind::X32Cd { exact: true },
            &[ShellCommand::OpenDebugger][..],
        ),
    ] {
        let disc = DiscReading {
            kind,
            video_fault: false,
            tray: None,
            titles: vec!["Disc".into()],
            short: "Disc".into(),
            detail: "Disc".into(),
        };
        let mut script = UiScript::default();
        let mut model = running(&EMPTY);
        model.status.cd = Some(&disc);
        let closed = script.frame(model, []);
        script.frame(model, [closed.click("Debug")]);
        let menu = script.frame(model, []);
        assert_eq!(
            menu.node(Role::MenuItem, "Open debugger").1.is_disabled(),
            expected.is_empty()
        );
        if !expected.is_empty() {
            let clicked = script.frame(model, [menu.click("Open debugger")]);
            assert_eq!(clicked.output.commands, expected);
        }
    }
}

#[test]
fn debug_menu_opens_the_neo_geo_cd_debugger() {
    use top_ui::shell::{DiscKind, DiscReading};

    let disc = DiscReading {
        kind: DiscKind::NeoGeoCd,
        video_fault: false,
        tray: None,
        titles: vec!["Disc".into()],
        short: "Disc".into(),
        detail: "Disc".into(),
    };
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.status.cd = Some(&disc);
    let closed = script.frame(model, []);
    script.frame(model, [closed.click("Debug")]);
    let menu = script.frame(model, []);
    assert!(!menu.node(Role::MenuItem, "Open debugger").1.is_disabled());
    let clicked = script.frame(model, [menu.click("Open debugger")]);
    assert_eq!(clicked.output.commands, [ShellCommand::OpenDebugger]);
}

#[test]
fn debug_menu_opens_each_vdp_viewer_by_name() {
    use top_ui::{
        debugger::ViewRequest,
        vdp::{Viewer, Viewers},
    };
    let probe = vdp_fixture::Synthetic::default();
    for viewer in Viewer::ALL {
        let mut script = UiScript {
            surface: Some(([1280, 800], 1.)),
            ..Default::default()
        };
        let mut viewers = Viewers::default();
        let model = running(&EMPTY);
        let closed = script.frame(model, []);
        script.frame(model, [closed.click("Debug")]);
        let menu = script.frame(model, []);
        menu.node(Role::MenuItem, viewer.title());
        menu.node(Role::MenuItem, "Record performance (120 s)");
        let clicked = script.frame(model, [menu.click(viewer.title())]);
        assert_eq!(
            clicked.output.commands,
            [ShellCommand::OpenVdpViewer(viewer)]
        );
        viewers.open(viewer);
        let _ = ViewRequest::vdp_only(viewers.capture()).capture(&probe);
        script.frame_with(model, [], |ui| viewers.show(ui));
        let shown = script.frame_with(model, [], |ui| viewers.show(ui));
        shown.node(Role::Window, viewer.title());
        shown.no_text("Waiting for a VDP snapshot.");
        if viewer == Viewer::Registers {
            shown.text("Window X=320 (right) · Y=24 (above)");
        }
        if matches!(viewer, Viewer::Tiles | Viewer::Planes) {
            for line in 0..4 {
                shown.node(Role::Button, &format!("Palette line {line}"));
            }
        }
        match viewer {
            Viewer::Tiles => {
                shown.node(Role::Image, "VRAM tiles");
            }
            Viewer::Planes => {
                shown.node(Role::Image, "Plane A");
            }
            Viewer::Sprites => {
                shown.node(Role::Image, "Selected sprite");
            }
            _ => {}
        }
        if let Ok(dir) = std::env::var("TOP_UI_DUMP") {
            std::fs::write(format!("{dir}/vdp-{viewer:?}-1280x800.rgba"), &shown.pixels).unwrap();
        }

        if viewer == Viewer::Palette {
            assert!(
                shown
                    .tree
                    .nodes
                    .iter()
                    .any(|(_, n)| n.role() == Role::Button
                        && n.label().is_some_and(|s| s.starts_with("CRAM $00,")))
            );
        }
        let tabs: &[(&str, &str)] = match viewer {
            Viewer::Planes => &[("Plane B", "Plane B"), ("Window", "Window")],
            Viewer::Sprites => &[("Sprite layer", "Sprite plane")],
            _ => &[],
        };
        let mut last = shown;
        for (tab, image) in tabs {
            script.frame_with(model, [last.click(tab)], |ui| viewers.show(ui));
            last = script.frame_with(model, [], |ui| viewers.show(ui));
            last.node(Role::Image, image);
            if let Ok(dir) = std::env::var("TOP_UI_DUMP") {
                std::fs::write(format!("{dir}/vdp-{tab}-1280x800.rgba"), &last.pixels).unwrap();
            }
        }
        viewers.close_all();
        assert!(!viewers.any_open());
        let closed = script.frame_with(model, [], |ui| viewers.show(ui));
        assert!(closed.find(Role::Window, viewer.title()).is_none());
    }
}

#[test]
fn paused_vdp_images_survive_a_painter_reset() {
    use top_ui::{
        debugger::ViewRequest,
        vdp::{Viewer, Viewers},
    };
    let mut script = UiScript {
        surface: Some(([1280, 800], 1.)),
        ..Default::default()
    };
    let mut viewers = Viewers::default();
    viewers.open(Viewer::Tiles);
    let _ = ViewRequest::vdp_only(viewers.capture()).capture(&vdp_fixture::Synthetic::default());
    let model = running(&EMPTY);
    script.frame_with(model, [], |ui| viewers.show(ui));
    let before = script.frame_with(model, [], |ui| viewers.show(ui));
    script.bridge.reset_device(&mut script.painter);
    viewers.reset_device();
    let after = script.frame_with(model, [], |ui| viewers.show(ui));
    assert_eq!(before.pixels, after.pixels);
}

#[test]
fn volume_aliases_repeat_and_conflicts_use_the_binding_table() {
    let mut script = UiScript::default();
    let model = running(&EMPTY);
    for (key, modifiers, expected) in [
        (Key::Equals, Modifiers::NONE, ShellCommand::VolumeUp),
        (Key::Equals, Modifiers::SHIFT, ShellCommand::VolumeUp),
        (Key::Plus, Modifiers::SHIFT, ShellCommand::VolumeUp),
        (Key::Plus, Modifiers::NONE, ShellCommand::VolumeUp),
        (Key::Minus, Modifiers::NONE, ShellCommand::VolumeDown),
        (Key::Minus, Modifiers::SHIFT, ShellCommand::VolumeDown),
    ] {
        let event = UiEvent::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers,
        };
        assert_eq!(
            script
                .frame(model, [event, key_event(key, false)])
                .output
                .commands,
            [expected]
        );
    }
    let alias = KeyboardShortcut::new(Modifiers::SHIFT, Key::Plus);
    assert_eq!(
        script.shell.hotkeys.bind(Hotkey::Screenshot, Some(alias)),
        Ok(Some(Hotkey::VolumeUp))
    );
    assert_eq!(script.shell.hotkeys.binding(Hotkey::VolumeUp), None);
    assert_eq!(
        script.press(model, Key::Equals).output.commands,
        [ShellCommand::Screenshot]
    );
    script.shell.hotkeys.bind(Hotkey::Screenshot, None).unwrap();
    assert!(script.press(model, Key::Plus).output.commands.is_empty());
}

#[test]
#[allow(clippy::cast_possible_truncation, clippy::too_many_lines)] // One headless picker/export journey; coordinates fit f32.
fn vdp_palette_picker_sprite_layout_and_export_menu() {
    use top_ui::{
        debugger::ViewRequest,
        vdp::{Action as VdpAction, Viewer, Viewers},
    };
    fn dump(name: &str, state: &State, size: [u32; 2]) {
        if let Ok(dir) = std::env::var("TOP_UI_DUMP") {
            let image = top_ui::ColorImage::from_rgba_unmultiplied(
                [size[0] as usize, size[1] as usize],
                &state.pixels,
            );
            std::fs::write(
                format!("{dir}/{name}.png"),
                top_ui::vdp::png(&image).unwrap(),
            )
            .unwrap();
        }
    }
    let mut script = UiScript {
        surface: Some(([1280, 800], 1.)),
        ..Default::default()
    };
    let mut viewers = Viewers::default();
    let _ = ViewRequest::vdp_only(viewers.capture()).capture(&vdp_fixture::Synthetic::default());
    let model = running(&EMPTY);
    viewers.open(Viewer::Palette);
    script.frame_with(model, [], |ui| viewers.show(ui));
    let shown = script.frame_with(model, [], |ui| viewers.show(ui));
    let (id, _) = shown
        .tree
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == Role::Button
                && n.label()
                    .is_some_and(|label| label.starts_with("CRAM $01,"))
        })
        .unwrap();
    script.frame_with(
        model,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: *id,
            target_tree: TreeId::ROOT,
            data: None,
        })],
        |ui| viewers.show(ui),
    );
    let picker = script.frame_with(model, [], |ui| viewers.show(ui));
    picker.node(Role::Dialog, "Edit CRAM $01");
    // Modal containers have no AccessKit bounds; inspect their visible content.
    let heading = picker
        .node(Role::Label, "Edit CRAM $01")
        .1
        .bounds()
        .unwrap();
    let bottom = picker.node(Role::Button, "Done").1.bounds().unwrap();
    let swatch = shown
        .tree
        .nodes
        .iter()
        .find(|(node_id, _)| node_id == id)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    assert!(heading.x0 >= swatch.x1 && heading.y0 >= swatch.y1);
    assert!(heading.x0 >= 0. && heading.y0 >= 0. && bottom.x1 <= 1280. && bottom.y1 <= 800.);
    picker.no_text("Paused: step one field to update the game picture.");
    assert!(picker.find(Role::Button, "Apply").is_none());
    viewers.set_capture_ready(true);
    viewers.set_status(false, true, false);
    let partial = script.frame_with(model, [], |ui| viewers.show(ui));
    partial.text("Paused · changes preview on the game picture.");
    partial.no_text("Paused: step one field to update the game picture.");
    viewers.set_status(false, true, true);
    let picker = script.frame_with(model, [], |ui| viewers.show(ui));
    picker.text("Paused · changes preview on the game picture.");
    let slider = picker.node(Role::Slider, "R").0;
    script.frame_with(
        model,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_node: slider,
            target_tree: TreeId::ROOT,
            data: None,
        })],
        |ui| viewers.show(ui),
    );
    script.frame_with(model, [], |ui| viewers.show(ui));
    let arrow = script.frame_with(
        model,
        [
            key_event(Key::ArrowRight, true),
            key_event(Key::ArrowRight, false),
        ],
        |ui| viewers.show(ui),
    );
    assert!(arrow.output.commands.is_empty());
    assert!(matches!(
        viewers.take_actions().as_slice(),
        [VdpAction::SetPalette {
            index: 1,
            word: 0x4,
            locked: false
        }]
    ));
    dump("palette-picker", &arrow, [1280, 800]);
    let locked = script.frame_with(model, [arrow.click("Lock")], |ui| viewers.show(ui));
    assert!(matches!(
        viewers.take_actions().as_slice(),
        [VdpAction::SetPalette {
            index: 1,
            word: 0x4,
            locked: true
        }]
    ));
    let slider = locked.node(Role::Slider, "R").0;
    script.frame_with(
        model,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_node: slider,
            target_tree: TreeId::ROOT,
            data: None,
        })],
        |ui| viewers.show(ui),
    );
    script.frame_with(model, [], |ui| viewers.show(ui));
    let changed = script.frame_with(
        model,
        [
            key_event(Key::ArrowRight, true),
            key_event(Key::ArrowRight, false),
        ],
        |ui| viewers.show(ui),
    );
    assert!(matches!(
        viewers.take_actions().as_slice(),
        [VdpAction::SetPalette {
            index: 1,
            word: 0x6,
            locked: true
        }]
    ));
    let reverted = script.frame_with(model, [changed.click("Revert")], |ui| viewers.show(ui));
    assert!(matches!(
        viewers.take_actions().as_slice(),
        [VdpAction::SetPalette {
            index: 1,
            word: 0x2,
            locked: false
        }]
    ));
    script.frame_with(model, [reverted.click("Done")], |ui| viewers.show(ui));
    assert!(!viewers.editing_palette());
    viewers.close_all();
    let _ = ViewRequest::vdp_only(viewers.capture()).capture(&vdp_fixture::Synthetic::default());
    viewers.open(Viewer::Sprites);
    script.frame_with(model, [], |ui| viewers.show(ui));
    let shown = script.frame_with(model, [], |ui| viewers.show(ui));
    let preview = shown
        .node(Role::Image, "Selected sprite")
        .1
        .bounds()
        .unwrap();
    let row = shown.node(Role::Button, "● #00").1.bounds().unwrap();
    assert!(preview.x0 > row.x1);
    assert!(preview.y0 < row.y1 + 40.);
    dump("sprite-layout", &shown, [1280, 800]);
    let pos = [
        f64::midpoint(preview.x0, preview.x1) as f32,
        f64::midpoint(preview.y0, preview.y1) as f32,
    ];
    let events = [true, false].map(|pressed| UiEvent::PointerButton {
        pos,
        button: top_ui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    script.frame_with(model, events, |ui| viewers.show(ui));
    script.tick += 20; // Capture the settled context menu after its entrance animation.
    let menu = script.frame_with(model, [], |ui| viewers.show(ui));
    menu.node(Role::Button, "Copy image");
    menu.node(Role::Button, "Save image…");
    menu.node(Role::Button, "Save original format…");
    dump("sprite-context-menu", &menu, [1280, 800]);
    script.frame_with(model, [menu.click("Save original format…")], |ui| {
        viewers.show(ui);
    });
    let actions = viewers.take_actions();
    let [VdpAction::Save(export)] = actions.as_slice() else {
        panic!("save request");
    };
    assert_eq!(export.name, "sprite-00");
    assert_eq!(export.extension(), "bin");
}

#[test]
fn vdp_sprite_preview_stacks_in_a_narrow_window() {
    use top_ui::{
        debugger::ViewRequest,
        vdp::{Viewer, Viewers},
    };
    let mut script = UiScript {
        surface: Some(([640, 800], 1.)),
        ..Default::default()
    };
    let mut viewers = Viewers::default();
    let _ = ViewRequest::vdp_only(viewers.capture()).capture(&vdp_fixture::Synthetic::default());
    viewers.open(Viewer::Sprites);
    let model = running(&EMPTY);
    script.frame_with(model, [], |ui| viewers.show(ui));
    let shown = script.frame_with(model, [], |ui| viewers.show(ui));
    let image = shown
        .node(Role::Image, "Selected sprite")
        .1
        .bounds()
        .unwrap();
    let row = shown.node(Role::Button, "● #00").1.bounds().unwrap();
    assert!(image.y0 > row.y1 + 100.);
    assert!(image.x1 <= 640. && image.y1 <= 800.);
    if let Ok(dir) = std::env::var("TOP_UI_DUMP") {
        let image = top_ui::ColorImage::from_rgba_unmultiplied([640, 800], &shown.pixels);
        std::fs::write(
            format!("{dir}/sprite-layout-narrow.png"),
            top_ui::vdp::png(&image).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn debug_modified_status_persists_without_a_toast() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.debug_modified = true;
    for _ in 0..2 {
        let shown = script.frame(model, []);
        shown.text("Debug-modified");
    }
}

#[test]
fn legacy_md_probe_captures_without_native_sms_methods() {
    use top_host_api::Probe;
    let probe = vdp_fixture::Synthetic::default();
    let view = top_ui::debugger::Debugger::default()
        .view_request()
        .capture(&probe);
    let cpu = &view.cpus()[0];
    assert_eq!(view.memory_len(cpu.space), None);
    assert_eq!(view.io_space(cpu.source), None);
    assert!(view.sms_vdp().is_none());
    let mut out = [0];
    view.peek(cpu.space, 0xff_0000, &mut out).unwrap();
    assert_eq!(out, [0xa5]);
}

#[test]
fn md_capture_keeps_release_hints_visible_and_suspends_application_hotkeys() {
    use top_host_api::DevicePath;
    use top_ui::shell::{TypingDevice, TypingState, typing_chord};

    let mut script = UiScript::default();
    let model = running(&EMPTY);
    let device = TypingDevice {
        path: DevicePath::port(0),
        label: "Saturn keyboard".into(),
        plain_escape: false,
    };
    script.shell.set_typing(TypingState {
        devices: vec![device.clone()],
        active: Some(DevicePath::port(0)),
    });
    script.shell.set_mouse_capture(Some(true));
    let frame = script.frame(model, []);
    let expected_hint = format!("{} or Keyboard menu leaves typing mode", typing_chord());
    frame.text("Typing: Saturn keyboard");
    frame.text(&expected_hint);
    frame.text("Mouse captured");
    frame.text("Ctrl+Shift+M releases the mouse");
    let keyboard_hint = frame.node(Role::Label, &expected_hint).1.bounds().unwrap();
    let mouse_hint = frame
        .node(Role::Label, "Ctrl+Shift+M releases the mouse")
        .1
        .bounds()
        .unwrap();
    assert!(keyboard_hint.y1 < mouse_hint.y0);
    let area = frame.output.game_rect.unwrap();
    assert!(keyboard_hint.y0 >= f64::from(area.y));
    assert!(mouse_hint.y1 <= f64::from(area.y + area.height));
    // Unbound host hotkeys that pass the platform keyboard rule still work
    // in typing mode (ADR-0067 §4.2 H6).
    assert_eq!(
        script
            .frame(model, [key_event(Key::F11, true)])
            .output
            .commands,
        [ShellCommand::ToggleFullscreen]
    );
    script.shell.set_typing(TypingState {
        devices: vec![device],
        active: None,
    });
    script.shell.set_mouse_capture(Some(false));
    let released = script.frame(model, []);
    released.no_text("Typing: Saturn keyboard");
    released.text("Ctrl+Shift+M captures the mouse");
    assert_eq!(
        script
            .frame(model, [key_event(Key::P, true)])
            .output
            .commands,
        [ShellCommand::TogglePause]
    );
}

#[test]
fn mouse_capture_menu_works_after_the_available_hint_fades() {
    let mut script = UiScript::default();
    let model = running(&EMPTY);
    script.shell.set_mouse_capture(Some(false));
    script
        .frame(model, [])
        .text("Ctrl+Shift+M captures the mouse");
    script.tick += 300;
    let quiet = script.frame(model, []);
    quiet.no_text("Ctrl+Shift+M captures the mouse");
    script.frame(model, [quiet.click("Mouse Input")]);
    let menu = script.frame(model, []);
    let capture = script.frame(model, [menu.click("Capture mouse")]);
    assert_eq!(capture.output.commands, [ShellCommand::MouseCapture(true)]);
    script.shell.set_mouse_capture(Some(true));
    script.tick += 300;
    script
        .frame(model, [])
        .text("Ctrl+Shift+M releases the mouse");
}

#[test]
fn list_view_controls_wrap_in_a_narrow_window() {
    use top_ui::game_list::ViewMode;

    for width in [400, 320] {
        let mut script = UiScript {
            surface: Some(([width, 720], 1.)),
            ..Default::default()
        };
        populate_library(&mut script.shell.library);
        script.shell.library.view.mode = ViewMode::List;
        script.frame(ShellModel::default(), []);
        let state = script.frame(ShellModel::default(), []);
        assert_apart(
            &state,
            &[
                "Filter",
                "Recently played",
                "Sort: Title ↑",
                "Filters",
                "Table view",
                "Grid view",
                "List view",
                "Refresh library and clear the search",
            ],
            width,
        );
    }
}

#[test]
fn library_controls_stay_on_one_line_at_1000_points() {
    use top_ui::game_list::{LibraryStatus, ViewMode};

    for (mode, systems_open, details_open) in [
        (ViewMode::Table, true, false),
        (ViewMode::Grid, false, false),
        (ViewMode::List, false, false),
    ] {
        let mut script = UiScript {
            surface: Some(([1000, 600], 1.)),
            ..Default::default()
        };
        populate_library(&mut script.shell.library);
        script.shell.library.set_status(LibraryStatus {
            folders: 1,
            scanning: false,
        });
        script.shell.library.view.mode = mode;
        script.shell.library.view.systems_open = systems_open;
        script.shell.library.view.details_open = details_open;
        script.frame(ShellModel::default(), []);
        let state = script.frame(ShellModel::default(), []);
        let filter = state.node(Role::Label, "Filter").1.bounds().unwrap();
        let refresh = state
            .node(Role::Button, "Refresh library and clear the search")
            .1
            .bounds()
            .unwrap();
        let filter_mid = f64::midpoint(filter.y0, filter.y1);
        let refresh_mid = f64::midpoint(refresh.y0, refresh.y1);
        assert!(
            (filter_mid - refresh_mid).abs() < 4.,
            "{mode:?} (systems_open={systems_open}, details_open={details_open}): Refresh wrapped ({refresh_mid} vs {filter_mid})",
        );
        assert!(
            filter.x1 < refresh.x0,
            "{mode:?} (systems_open={systems_open}, details_open={details_open}): Refresh overlapped Filter"
        );
    }
}

#[test]
fn library_controls_do_not_shift_while_typing_or_scanning_at_1000_points() {
    use top_ui::game_list::{LibraryStatus, ViewMode};

    for (mode, systems_open, details_open, expected_rows) in [
        (ViewMode::Table, true, false, 1),
        (ViewMode::Table, true, true, 1),
        (ViewMode::Grid, false, false, 1),
        (ViewMode::List, false, false, 1),
    ] {
        let mut script = UiScript {
            surface: Some(([1000, 600], 1.)),
            ..Default::default()
        };
        populate_library(&mut script.shell.library);
        script.shell.library.set_status(LibraryStatus {
            folders: 1,
            scanning: false,
        });
        script.shell.library.view.mode = mode;
        script.shell.library.view.systems_open = systems_open;
        script.shell.library.view.details_open = details_open;
        script.frame(ShellModel::default(), []);
        let initial = script.frame(ShellModel::default(), []);

        let filter_node = |state: &State| {
            state
                .tree
                .nodes
                .iter()
                .find(|(_, node)| node.role() == Role::TextInput)
                .map(|(id, node)| (*id, node.bounds().unwrap()))
                .expect("Filter TextInput")
        };

        let measure = |state: &State| {
            let field = filter_node(state).1;
            let refresh = state
                .node(Role::Button, "Refresh library and clear the search")
                .1
                .bounds()
                .unwrap();
            let field_mid = f64::midpoint(field.y0, field.y1);
            let refresh_mid = f64::midpoint(refresh.y0, refresh.y1);
            let rows = if (field_mid - refresh_mid).abs() < 4. {
                1
            } else {
                2
            };
            (field.x1 - field.x0, rows)
        };

        let (initial_width, initial_rows) = measure(&initial);
        assert_eq!(
            initial_rows, expected_rows,
            "{mode:?} (systems_open={systems_open}, details_open={details_open}): unexpected initial row count"
        );

        let focus = UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: filter_node(&initial).0,
            data: None,
        });
        script.frame(ShellModel::default(), [focus]);
        script.frame(ShellModel::default(), [UiEvent::Text("S".into())]);
        let typed = script.frame(ShellModel::default(), []);
        let (typed_width, typed_rows) = measure(&typed);
        assert!(
            (typed_width - initial_width).abs() < 0.5,
            "{mode:?} (systems_open={systems_open}, details_open={details_open}): filter width shifted on typing ({initial_width} -> {typed_width})"
        );
        assert_eq!(
            typed_rows, initial_rows,
            "{mode:?} (systems_open={systems_open}, details_open={details_open}): row count changed on typing"
        );

        script.shell.library.set_status(LibraryStatus {
            folders: 1,
            scanning: true,
        });
        script.frame(ShellModel::default(), []);
        let scanning = script.frame(ShellModel::default(), []);
        let (scan_width, scan_rows) = measure(&scanning);
        assert!(
            (scan_width - initial_width).abs() < 0.5,
            "{mode:?} (systems_open={systems_open}, details_open={details_open}): filter width shifted when scanning ({initial_width} -> {scan_width})"
        );
        assert_eq!(
            scan_rows, initial_rows,
            "{mode:?} (systems_open={systems_open}, details_open={details_open}): row count changed when scanning"
        );
    }
}

#[test]
fn scaled_sram_game_keeps_controls_and_status_on_single_rows() {
    let board = BoardReading {
        short: "SRAM",
        full: "SRAM",
        source: BoardSource::Header,
        console: None,
        tape: None,
        pocket: false,
        neogeo: None,
    };
    let mut model = running(&EMPTY);
    model.status.board = Some(&board);
    model.status.speed = Some(SpeedReading {
        ratio: 1.,
        band: SpeedBand::Full,
    });
    model.status.rewind_seconds = Some(10.);
    model.status.video_backend = Some("direct3d11");
    model.status.audio = Some(AudioState {
        band: AudioBand::Recovering,
        muted: false,
    });
    model.status.fired_hacks = &[("A", "A"), ("B", "B")];
    for (surface, scale) in [([1152, 720], 2.), ([1152, 722], 1.5), ([1920, 1080], 2.)] {
        let mut script = UiScript {
            surface: Some((surface, scale)),
            ..Default::default()
        };
        script.frame(model, []);
        let shown = script.frame(model, []);
        let bounds = |role, name| shown.node(role, name).1.bounds().unwrap();
        let start = bounds(Role::Button, "Open game");
        let settings = bounds(Role::Button, "Open settings");
        assert!((settings.y0 - start.y0).abs() < 1.);
        assert!(settings.x1 <= f64::from(surface[0]) / f64::from(scale));
        let first = bounds(Role::Label, "Speed 100 %");
        let last = bounds(Role::Label, "Board SRAM · Inferred from header");
        assert!((last.y0 - first.y0).abs() < 1., "{first:?} {last:?}");
        assert!(last.x1 <= f64::from(surface[0]) / f64::from(scale));
        let game = shown.output.game_rect.unwrap();
        assert!(game.height >= surface[1] - 264, "{game:?}");
        let clicked = script.frame(model, [shown.click("Open settings")]);
        assert_eq!(clicked.output.commands, [ShellCommand::OpenSettings]);
        let mut paused = model;
        paused.game.as_mut().unwrap().paused = true;
        let next = script.frame(paused, []);
        assert_eq!(next.output.game_rect, Some(game));
        let resume = next.node(Role::Button, "Resume").1.bounds().unwrap();
        assert!((resume.y0 - start.y0).abs() < 1.);
        assert_eq!(start.y1 - start.y0 > 44., surface[0] == 1920);
    }
}

#[allow(clippy::large_types_passed_by_value)] // Test driver mirrors the shell’s by-value model.
fn enter_capture(script: &mut UiScript, model: ShellModel<'_>) {
    let shown = script.frame(model, []);
    script.frame(model, [shown.click("View")]);
    let menu = script.frame(model, []);
    script.frame(model, [menu.click("Hide interface (for capture)")]);
}

#[test]
fn game_only_capture_ignores_chrome_notices_and_pointer_motion() {
    let mut script = UiScript {
        surface: Some(([800, 600], 2.)),
        ..Default::default()
    };
    let mut model = running(&EMPTY);
    enter_capture(&mut script, model);
    script.shell.set_launching(Some(top_ui::shell::Launching {
        title: "Next game".into(),
        elapsed: 2.,
        game: None,
        cloud_file: None,
    }));
    let whole = Rect {
        x: 0,
        y: 0,
        width: 800,
        height: 600,
    };
    for fullscreen in [false, true, false] {
        model.fullscreen = fullscreen;
        model.status.video_backend = Some("direct3d11");
        model.status.save_failures += 1;
        model.status.rewind_seconds = Some(10.);
        model.notice = Some(Notice {
            message: "Not part of the recording",
            reveal_screenshot: false,
            copy_path: None,
            until: 30.,
        });
        let frame = script.frame(model, [UiEvent::PointerMoved([12., 1.])]);
        assert!(frame.output.game_only);
        assert_eq!(frame.output.game_rect, Some(whole));
        assert_eq!(frame.output.video_rect, Some(whole));
        assert_eq!(frame.cursor_icon, CursorIcon::None);
        assert!(frame.find(Role::Button, "Game").is_none());
        frame.no_text("Slot 1");
        frame.no_text("Loading Next game… 2 s");
        frame.no_text("Not part of the recording");
        assert!(
            frame
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p == &frame.pixels[..4])
        );
        assert_ne!(&frame.pixels[..4], &[0, 0, 0, 255]);
    }
    let restored = script.press(model, Key::Escape);
    assert!(!restored.output.game_only);
    restored.node(Role::Button, "View");
    restored.text("Slot 1");
    restored.text("Loading Next game… 2 s");
    assert!(restored.output.video_rect.unwrap().height < whole.height);
}

#[test]
fn game_only_capture_keeps_aspect_and_restores_library() {
    let mut script = UiScript {
        surface: Some(([960, 540], 1.25)),
        ..Default::default()
    };
    let model = running(&EMPTY);
    enter_capture(&mut script, model);
    let frame = script.frame(model, []);
    assert_eq!(
        frame.output.video_rect,
        Some(Rect {
            x: 120,
            y: 0,
            width: 720,
            height: 540
        })
    );
    let library = script.frame(ShellModel::default(), []);
    assert!(!library.output.game_only);
    library.node(Role::Button, "View");
    assert!(!script.frame(model, []).output.game_only);
}

/// UX-A5: the details lead with player facts; codes, paths and hashes sit
/// under "Technical", folded for players and open for developers.
#[test]
fn game_details_fold_technical_facts_by_audience() {
    for audience in Audience::ALL {
        let mut script = UiScript {
            surface: Some(([1152, 820], 1.)),
            ..UiScript::default()
        };
        populate_library(&mut script.shell.library);
        let model = ShellModel {
            audience,
            ..Default::default()
        };
        script.frame(model, []);
        let state = script.frame(model, []);
        assert!(
            state.find(Role::DisclosureTriangle, "Technical").is_some(),
            "{audience:?}"
        );
        assert!(
            state.find(Role::Label, "Last played").is_some(),
            "{audience:?}"
        );
        for technical in ["Code", "File", "CRC32", "SHA-1", "Board"] {
            assert_eq!(
                state.find(Role::Label, technical).is_some(),
                audience.is_developer(),
                "{audience:?}: {technical}"
            );
        }
    }
}

/// A Sega disc shows the console it starts on in the details, without a
/// menu, and choosing another one stores it (#2126).
#[test]
fn sega_disc_details_show_and_change_the_disc_system() {
    use top_ui::game_list::{CartridgeDetails, DiscTargetChoice, Game, GameId, System};
    let game = |disc_target| Game {
        id: GameId(9),
        title: "Synthetic disc".into(),
        details: CartridgeDetails {
            disc_target,
            ..CartridgeDetails::default()
        },
        sha1: None,
        system: None,
        catalogue_system: System::MegaCd,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
    };
    let mut script = UiScript {
        surface: Some(([1152, 820], 1.)),
        ..UiScript::default()
    };
    let model = ShellModel::default();
    script.shell.library.set_games([game(None)]);
    script.frame(model, []);
    let plain = script.frame(model, []);
    assert!(plain.find(Role::Label, "Disc system").is_none());

    script
        .shell
        .library
        .set_games([game(Some(DiscTargetChoice::Auto))]);
    script.frame(model, []);
    let closed = script.frame(model, []);
    closed.node(Role::Label, "Disc system");
    let combo = closed.node(Role::ComboBox, "Detect automatically").0;
    script.frame(
        model,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: combo,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    let open = script.frame(model, []);
    let chosen = script.frame(model, [open.click("Use 32X CD")]);
    assert!(chosen.output.commands.contains(&ShellCommand::DiscTarget(
        GameId(9),
        DiscTargetChoice::X32Cd
    )));
}

/// One line for each slot beside the game's own: what is in it, the other
/// games of the system, and a file (ADR-0066 rule B5).
#[test]
fn a_game_with_a_second_slot_shows_and_changes_what_is_in_it() {
    use top_ui::game_list::{AttachChoice, AttachedSlot, CartridgeDetails, Game, GameId, System};
    let game = |id, title: &str, system, attached| Game {
        id: GameId(id),
        title: title.into(),
        details: CartridgeDetails {
            attached,
            ..CartridgeDetails::default()
        },
        sha1: None,
        system: None,
        catalogue_system: system,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
    };
    let slot = |current: Option<&str>| {
        vec![AttachedSlot {
            label: "library-slot-gamecom-second",
            current: current.map(Into::into),
        }]
    };
    let mut script = UiScript {
        surface: Some(([1152, 820], 1.)),
        ..UiScript::default()
    };
    let model = ShellModel::default();
    script
        .shell
        .library
        .set_games([game(9, "Alpha", System::Gamecom, Vec::new())]);
    script.frame(model, []);
    let plain = script.frame(model, []);
    assert!(plain.find(Role::Label, "Attached").is_none());

    let click = |target_node| {
        UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node,
            target_tree: TreeId::ROOT,
            data: None,
        })
    };
    for (current, shown, choose, choice) in [
        (None, "Nothing", "Beta", AttachChoice::Game(GameId(10))),
        (Some("Beta"), "Beta", "Nothing", AttachChoice::Nothing),
        (Some("Beta"), "Beta", "Choose a file…", AttachChoice::File),
    ] {
        script.shell.library.set_games([
            game(9, "Alpha", System::Gamecom, slot(current)),
            game(10, "Beta", System::Gamecom, Vec::new()),
            game(11, "Gamma", System::Lynx, Vec::new()),
        ]);
        script.frame(model, []);
        let closed = script.frame(model, []);
        closed.node(Role::Label, "Attached");
        closed.node(Role::Label, "Second cartridge slot");
        let combo = closed.node(Role::ComboBox, shown).0;
        script.frame(model, [click(combo)]);
        let open = script.frame(model, []);
        // The library has a row of the same name, so take the button that
        // came with the menu.
        let entry = open.tree.nodes.iter().find(|(id, node)| {
            node.role() == Role::Button
                && node.label() == Some(choose)
                && closed.tree.nodes.iter().all(|(known, _)| known != id)
        });
        let entry = entry.unwrap_or_else(|| panic!("no entry {choose:?}")).0;
        let chosen = script.frame(model, [click(entry)]);
        let command = ShellCommand::Attach(GameId(9), 0, choice);
        assert!(chosen.output.commands.contains(&command), "{choose}");
        script.frame(model, []);
    }
}

/// A title of the build has no file, so what needs one is absent, not
/// disabled (ADR-0066 rule B2).
#[test]
fn a_title_of_the_build_has_no_file_commands() {
    use top_ui::game_list::{CartridgeDetails, Game, GameId, System};
    let game = |built_in| Game {
        id: GameId(9),
        title: "Synthetic card".into(),
        details: CartridgeDetails {
            built_in,
            ..CartridgeDetails::default()
        },
        sha1: None,
        system: None,
        catalogue_system: System::GameGear,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
    };
    let model = ShellModel::default();
    for built_in in [false, true] {
        let mut script = UiScript {
            surface: Some(([1152, 820], 1.)),
            ..UiScript::default()
        };
        script.shell.library.set_games([game(built_in)]);
        script
            .shell
            .library
            .set_status(top_ui::game_list::LibraryStatus {
                folders: 1,
                ..Default::default()
            });
        script.frame(model, []);
        let page = script.frame(model, []);
        for tab in ["Soundtrack", "ROM hacks"] {
            assert_eq!(page.find(Role::Tab, tab).is_none(), built_in, "{tab}");
        }
        for tab in ["Details", "Saves", "Cheats"] {
            page.node(Role::Tab, tab);
        }
        script.frame(model, [page.click("More game actions")]);
        let menu = script.frame(model, []);
        for item in ["Find ROM hacks…", "Show in folder"] {
            assert_eq!(menu.find(Role::Button, item).is_none(), built_in, "{item}");
        }
        let chosen = script.frame(model, [menu.click("Game settings")]);
        assert!(
            chosen
                .output
                .commands
                .contains(&ShellCommand::OpenLibraryGameSettings(GameId(9)))
        );
    }
}

#[test]
fn game_music_tab_controls_the_selected_disc_only() {
    use top_ui::game_list::{AudioTrack, Soundtrack, SoundtrackCommand, Transport};
    let mut script = UiScript {
        surface: Some(([1152, 820], 1.)),
        ..UiScript::default()
    };
    populate_library(&mut script.shell.library);
    let model = ShellModel::default();
    let first = script.frame(model, []);
    // Player-first order (UX-A5).
    let tabs = ["Details", "Soundtrack", "Saves", "Cheats", "ROM hacks"]
        .map(|name| first.node(Role::Tab, name).1.bounds().unwrap());
    assert!(tabs.windows(2).all(|pair| pair[0].x1 <= pair[1].x0));
    let tab = |frame: &State, name: &str| {
        UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: frame.node(Role::Tab, name).0,
            target_tree: TreeId::ROOT,
            data: None,
        })
    };
    script.frame(model, [tab(&first, "Soundtrack")]);
    let game = script.shell.library.soundtrack_request().0.unwrap();
    script.shell.library.set_soundtrack(Some((
        game,
        Soundtrack {
            tracks: [
                AudioTrack {
                    number: 2,
                    sectors: 7500,
                },
                AudioTrack {
                    number: 3,
                    sectors: 9000,
                },
            ]
            .into(),
            ..Soundtrack::default()
        },
    )));
    let player = script.frame(model, []);
    // Player v2 (UX-C4): the album header, the icon transport and the
    // track rows; every command names the album it is for.
    player.node(Role::Label, "2 tracks · 3:40");
    player.node(Role::Label, "CD audio");
    for name in [
        "Shuffle",
        "Previous track",
        "Play track",
        "Next track",
        "Repeat track",
    ] {
        player.node(Role::Button, name);
    }
    player.node(Role::Button, "02. Track 02, 1:40");
    player.node(Role::Button, "03. Track 03, 2:00");
    script.frame(model, [player.click("Next track")]);
    assert_eq!(
        script.shell.library.soundtrack_request(),
        (
            Some(game),
            Some(SoundtrackCommand {
                game,
                transport: Transport::Next
            })
        )
    );
    script.frame(model, [player.click("03. Track 03, 2:00")]);
    assert_eq!(
        script.shell.library.soundtrack_request().1,
        Some(SoundtrackCommand {
            game,
            transport: Transport::Play(1)
        })
    );
    script.frame(model, [player.click("Shuffle")]);
    assert_eq!(
        script.shell.library.soundtrack_request().1,
        Some(SoundtrackCommand {
            game,
            transport: Transport::Shuffle
        })
    );
    script.frame(model, [tab(&player, "Details")]);
    assert_eq!(script.shell.library.soundtrack_request(), (None, None));
}

#[test]
fn game_music_tab_shows_neogeo_track_names_and_commands() {
    use top_ui::game_list::{AudioTrack, Soundtrack};
    let mut script = UiScript {
        surface: Some(([1152, 820], 1.)),
        ..UiScript::default()
    };
    populate_library(&mut script.shell.library);
    let model = ShellModel::default();
    let first = script.frame(model, []);
    let music_tab = UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_node: first.node(Role::Tab, "Soundtrack").0,
        target_tree: TreeId::ROOT,
        data: None,
    });
    script.frame(model, [music_tab]);
    let game = script.shell.library.soundtrack_request().0.unwrap();
    script.shell.library.set_soundtrack(Some((
        game,
        Soundtrack {
            tracks: [
                AudioTrack {
                    number: 1,
                    sectors: 4500,
                },
                AudioTrack {
                    number: 2,
                    sectors: 4500,
                },
            ]
            .into(),
            track_names: [Some("Title Theme".into()), None].into(),
            track_codes: [Some(0x02), Some(0x05)].into(),
            source_label: Some("YM2610".into()),
            loading: true,
            seekable: false,
            message: Some("Preparing track…".into()),
            ..Soundtrack::default()
        },
    )));
    let shown = script.frame(model, []);
    shown.node(Role::Label, "Preparing track…");
    shown.node(Role::Label, "YM2610");
    shown.node(Role::Label, "Title Theme");
    // The track being prepared is the current one.
    shown.node(Role::Button, "01. Title Theme, now playing, 1:00 left");
    shown.node(Role::Button, "02. Track 02 ($05), 1:00");
}

/// UX-C4 (#1048): Shuffle and Repeat are icon toggles whose state screen
/// readers hear, and the album header names the game.
#[test]
fn soundtrack_player_toggles_report_their_state() {
    use egui::accesskit::Toggled;
    use top_ui::game_list::{AudioTrack, Soundtrack};
    let mut script = UiScript {
        surface: Some(([1152, 820], 1.)),
        ..UiScript::default()
    };
    populate_library(&mut script.shell.library);
    let model = ShellModel::default();
    let first = script.frame(model, []);
    let tab = UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_node: first.node(Role::Tab, "Soundtrack").0,
        target_tree: TreeId::ROOT,
        data: None,
    });
    script.frame(model, [tab]);
    let game = script.shell.library.soundtrack_request().0.unwrap();
    let album = |shuffle, repeat| Soundtrack {
        tracks: [AudioTrack {
            number: 1,
            sectors: 4500,
        }]
        .into(),
        shuffle,
        repeat,
        ..Soundtrack::default()
    };
    script
        .shell
        .library
        .set_soundtrack(Some((game, album(true, false))));
    let shown = script.frame(model, []);
    shown.node(Role::Label, "1 track · 1:00");
    assert_eq!(
        shown.node(Role::Button, "Shuffle").1.toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        shown.node(Role::Button, "Repeat track").1.toggled(),
        Some(Toggled::False)
    );
    // Play and the track buttons are plain buttons.
    assert_eq!(shown.node(Role::Button, "Play track").1.toggled(), None);
    shown.node(Role::Slider, "Track position");
    script
        .shell
        .library
        .set_soundtrack(Some((game, album(false, true))));
    let flipped = script.frame(model, []);
    assert_eq!(
        flipped.node(Role::Button, "Shuffle").1.toggled(),
        Some(Toggled::False)
    );
    assert_eq!(
        flipped.node(Role::Button, "Repeat track").1.toggled(),
        Some(Toggled::True)
    );
}

/// UX-C4 (#1048): the Now playing bar shows the active album at the bottom
/// of the library whatever the player browses, sends its commands for that
/// album, and shows the album's game when its titles are clicked. It never
/// collides with the session's "Now playing" strip (UX-A4).
#[test]
#[allow(clippy::too_many_lines)] // End-to-end mini-bar persistence scenario.
fn soundtrack_now_playing_bar_survives_browsing() {
    use top_ui::game_list::{AudioTrack, Soundtrack, SoundtrackCommand, Transport};
    let mut script = UiScript {
        surface: Some(([1152, 820], 1.)),
        ..UiScript::default()
    };
    populate_library(&mut script.shell.library);
    let model = ShellModel::default();
    let first = script.frame(model, []);
    assert!(
        first
            .find(Role::Group, "Soundtrack: Copperline Rally")
            .is_none()
    );
    let album = GameId(2);
    let player = Soundtrack {
        tracks: [
            AudioTrack {
                number: 1,
                sectors: 7500,
            },
            AudioTrack {
                number: 2,
                sectors: 7500,
            },
        ]
        .into(),
        track_names: [Some("Opening".into()), None].into(),
        playing: true,
        position: 750,
        ..Soundtrack::default()
    };
    assert!(
        script
            .shell
            .library
            .set_now_playing(Some((album, player.clone())))
    );
    assert!(
        !script
            .shell
            .library
            .set_now_playing(Some((album, player.clone())))
    );
    assert_eq!(script.shell.library.now_playing(), Some(album));
    let shown = script.frame(model, []);
    let bar = |state: &State| {
        state.node(Role::Group, "Soundtrack: Copperline Rally");
        state.node(
            Role::Button,
            "Opening, from Copperline Rally. Show the soundtrack",
        );
        state.node(Role::Button, "Pause soundtrack");
        state.node(Role::Button, "Next soundtrack track");
        state.node(Role::Button, "Stop and close the player");
        assert!(
            state
                .find(Role::Group, "Now playing: Copperline Rally")
                .is_none()
        );
    };
    bar(&shown);
    // Browsing to another game keeps the bar and its album.
    let focus = UiEvent::Accessibility(ActionRequest {
        action: Action::Focus,
        target_node: shown.node(Role::Button, "Field Notes").0,
        target_tree: TreeId::ROOT,
        data: None,
    });
    script.frame(model, [focus]);
    let browsing = script.frame(model, []);
    bar(&browsing);
    assert_eq!(script.shell.library.now_playing(), Some(album));
    // Its commands name the active album, not the selected game.
    script.frame(model, [browsing.click("Next soundtrack track")]);
    assert_eq!(
        script.shell.library.soundtrack_request().1,
        Some(SoundtrackCommand {
            game: album,
            transport: Transport::Next
        })
    );
    script.frame(model, [browsing.click("Pause soundtrack")]);
    assert_eq!(
        script.shell.library.soundtrack_request().1,
        Some(SoundtrackCommand {
            game: album,
            transport: Transport::Toggle
        })
    );
    script.frame(model, [browsing.click("Stop and close the player")]);
    assert_eq!(
        script.shell.library.soundtrack_request().1,
        Some(SoundtrackCommand {
            game: album,
            transport: Transport::Close
        })
    );
    // The album's titles show its game, on its Soundtrack tab.
    script.frame(
        model,
        [browsing.click("Opening, from Copperline Rally. Show the soundtrack")],
    );
    script.frame(model, []);
    assert_eq!(script.shell.library.soundtrack_request().0, Some(album));
    // Paused, the bar stays with Play; the host hides it once stopped.
    let paused = Soundtrack {
        playing: false,
        paused: true,
        ..player
    };
    assert!(script.shell.library.set_now_playing(Some((album, paused))));
    script
        .frame(model, [])
        .node(Role::Button, "Play soundtrack");
    assert!(script.shell.library.set_now_playing(None));
    let gone = script.frame(model, []);
    assert!(
        gone.find(Role::Group, "Soundtrack: Copperline Rally")
            .is_none()
    );
}

/// UX-C4 and UX-C0: the playing track's equaliser moves only with full
/// motion; reduced motion and a paused album ask for no frames.
#[test]
fn soundtrack_equaliser_follows_the_motion_preference() {
    use top_ui::game_list::{AudioTrack, Soundtrack};
    let player = |playing: bool| Soundtrack {
        tracks: [AudioTrack {
            number: 1,
            sectors: 7500,
        }]
        .into(),
        playing,
        paused: !playing,
        position: 750,
        ..Soundtrack::default()
    };
    let settle = |motion, playing: bool| {
        let mut script = UiScript {
            surface: Some(([1152, 820], 1.)),
            ..UiScript::default()
        };
        populate_library(&mut script.shell.library);
        script
            .shell
            .library
            .set_now_playing(Some((GameId(2), player(playing))));
        let model = ShellModel {
            motion,
            ..ShellModel::default()
        };
        for _ in 0..8 {
            script.frame(model, []);
        }
        script.frame(model, []).repaint_after
    };
    let reduced = top_ui::motion::Motion::REDUCED;
    let full = top_ui::motion::Motion::FULL;
    assert!(
        settle(full, true) <= Duration::from_millis(50),
        "a playing equaliser moves"
    );
    let still = settle(reduced, true);
    assert!(still >= Duration::from_secs(1), "reduced motion: {still:?}");
    let paused = settle(full, false);
    assert!(paused >= Duration::from_secs(1), "paused: {paused:?}");
}

#[test]
fn game_menu_achievements_states_and_command() {
    use top_ui::achievements::{AchievementsState, StatusPill};

    let mut script = UiScript::default();
    let unavailable = ShellModel::default();
    let first = script.frame(unavailable, []);
    script.frame(unavailable, [first.click("Game")]);
    let menu = script.frame(unavailable, []);
    let (_, item) = menu.node(Role::MenuItem, "Achievements (Unavailable)");
    assert!(item.is_disabled());
    assert!(item.description().is_some());
    script.press(unavailable, Key::Escape);
    script.frame(unavailable, []);

    let signed_out_pill = StatusPill {
        state: AchievementsState::SignedOut,
        rich_presence: None,
        detail: None,
    };
    let mut signed_out = ShellModel::default();
    signed_out.status.achievements = Some(&signed_out_pill);
    let shown = script.frame(signed_out, []);
    script.frame(signed_out, [shown.click("Game")]);
    let menu = script.frame(signed_out, []);
    let (_, item) = menu.node(Role::MenuItem, "Achievements (Signed out)");
    assert!(!item.is_disabled());
    let clicked = script.frame(signed_out, [menu.click("Achievements (Signed out)")]);
    assert_eq!(clicked.output.commands, [ShellCommand::OpenAchievements]);

    let hardcore_pill = StatusPill {
        state: AchievementsState::Hardcore,
        rich_presence: Some("Level 1"),
        detail: None,
    };
    let mut hardcore = ShellModel::default();
    hardcore.status.achievements = Some(&hardcore_pill);
    let shown = script.frame(hardcore, []);
    script.frame(hardcore, [shown.click("Game")]);
    let menu = script.frame(hardcore, []);
    let (_, item) = menu.node(Role::MenuItem, "Achievements");
    assert!(!item.is_disabled());
    let clicked = script.frame(hardcore, [menu.click("Achievements")]);
    assert_eq!(clicked.output.commands, [ShellCommand::OpenAchievements]);
}

/// Open `title`'s menu on a fresh shell and return the pass that shows it.
#[allow(clippy::large_types_passed_by_value)] // Test helper accepting Copy ShellModel.
fn menu_of(model: ShellModel<'_>, title: &str, prepare: impl FnOnce(&mut Shell)) -> State {
    let mut script = UiScript::default();
    prepare(&mut script.shell);
    let closed = script.frame(model, []);
    script.frame(model, [closed.click(title)]);
    script.frame(model, [])
}

/// A paused game with rewind history, where every developer command is
/// enabled: what hides them in the Player view is the view alone.
fn stepping<'a>(
    slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT],
    audience: Audience,
) -> ShellModel<'a> {
    let mut model = running(slots);
    model.game.as_mut().unwrap().paused = true;
    model.status.rewind_fields = 1;
    model.audience = audience;
    model
}

/// The Developer view's Debug menu. The Player view has no Debug menu and
/// lists none of these anywhere (plan r3 §3).
const DEVELOPER_ITEMS: [&str; 9] = [
    "Record performance (120 s)",
    "Open debugger",
    "Event viewer",
    "Memory",
    "Enable integrity mode",
    "Advance frame",
    "Rewind one field",
    "Continue",
    "Step instruction",
];

/// UX-A1 (#1032): the Developer view is a strict superset. Every command
/// the shell had before the view existed is still exposed, by name.
#[test]
fn the_developer_view_exposes_every_command() {
    let model = stepping(&EMPTY, Audience::Developer);
    let memory = |shell: &mut Shell| shell.set_memory_windows(Some(false));
    let debug = menu_of(model, "Debug", memory);
    for item in DEVELOPER_ITEMS {
        debug.node(Role::MenuItem, item);
    }
    for viewer in top_ui::vdp::Viewer::ALL {
        debug.node(Role::MenuItem, viewer.title());
    }
    assert!(!debug.node(Role::MenuItem, "Advance frame").1.is_disabled());
    assert!(
        !debug
            .node(Role::MenuItem, "Rewind one field")
            .1
            .is_disabled()
    );

    let game = menu_of(model, "Game", |_| {});
    for item in [
        "Open game…",
        "Stop",
        "Reset",
        "Resume",
        "Rewind",
        "Fast-forward",
        "Achievements (Unavailable)",
    ] {
        game.node(Role::MenuItem, item);
    }
    let tools = menu_of(model, "Tools", |_| {});
    for item in ["Music", "ROM hacks…", "Compare with another game…"] {
        tools.node(Role::MenuItem, item);
    }
    let view = menu_of(model, "View", |_| {});
    for item in ["Toolbar", "Cheats", "Performance"] {
        view.node(Role::MenuItemCheckBox, item);
    }

    // Their keys answer.
    let mut script = UiScript::default();
    for (key, command) in [
        (Key::Period, ShellCommand::AdvanceFrame),
        (Key::Comma, ShellCommand::RewindField),
        (Key::F5, ShellCommand::Continue),
        (Key::F10, ShellCommand::StepInstruction),
    ] {
        assert_eq!(script.press(model, key).output.commands, [command]);
    }
}

/// UX-A1 (#1032): the Player view hides the developer set from every menu,
/// and their keys send nothing, while playing, saving and settings stay.
#[test]
fn the_player_view_hides_the_developer_commands_and_their_keys() {
    let model = stepping(&EMPTY, Audience::Player);
    let memory = |shell: &mut Shell| shell.set_memory_windows(Some(false));
    let bar = menu_of(model, "Game", memory);
    assert!(bar.find(Role::Button, "Debug").is_none());
    for item in DEVELOPER_ITEMS {
        assert!(bar.find(Role::MenuItem, item).is_none(), "{item}");
    }
    for item in [
        "Open game…",
        "Stop",
        "Reset",
        "Resume",
        "Rewind",
        "Fast-forward",
        "Save state",
        "Load state",
        "State slots…",
        "Achievements (Unavailable)",
        "Screenshot",
        "Quit",
    ] {
        bar.node(Role::MenuItem, item);
    }

    let tools = menu_of(model, "Tools", |_| {});
    assert!(tools.find(Role::MenuItem, "Music").is_none());
    assert!(
        tools
            .find(Role::MenuItem, "Compare with another game…")
            .is_none()
    );
    tools.node(Role::MenuItem, "ROM hacks…");
    // Only a patched game has a patched ROM to export.
    let export = "Export patched ROM…";
    assert!(tools.find(Role::MenuItem, export).is_none());
    let mut patched = model;
    patched.status.patched_rom = true;
    menu_of(patched, "Tools", |_| {}).node(Role::MenuItem, export);
    // One Screenshot item, in Game (UX-A2, M8).
    assert!(tools.find(Role::MenuItem, "Screenshot").is_none());

    let view = menu_of(model, "View", |_| {});
    assert!(view.find(Role::MenuItemCheckBox, "Performance").is_none());
    view.node(Role::MenuItemCheckBox, "Cheats");
    view.node(Role::MenuItemCheckBox, "Toolbar");
    assert!(view.find(Role::MenuItem, "Screenshot").is_none());

    // Frame stepping and the debugger's run keys send nothing; the
    // player's keys still do.
    let mut script = UiScript::default();
    for key in [Key::Period, Key::Comma, Key::F5, Key::F10] {
        assert!(
            script.press(model, key).output.commands.is_empty(),
            "{key:?}"
        );
    }
    for (key, command) in [
        (Key::P, ShellCommand::TogglePause),
        (Key::F11, ShellCommand::ToggleFullscreen),
        (Key::F2, ShellCommand::SaveSlot(slot(1))),
        (Key::F12, ShellCommand::Screenshot),
    ] {
        assert_eq!(script.press(model, key).output.commands, [command]);
    }
    // Rebinding a developer key does not let it through either.
    script
        .shell
        .hotkeys
        .bind(
            Hotkey::AdvanceFrame,
            Some(KeyboardShortcut::new(Modifiers::NONE, Key::F9)),
        )
        .unwrap();
    assert!(script.press(model, Key::F9).output.commands.is_empty());
}

/// The Help menu's "Developer tools" check item switches the view.
#[test]
fn help_developer_tools_switches_the_view() {
    use top_ui::accesskit::Toggled;
    for (audience, toggled, next) in [
        (Audience::Player, Toggled::False, Audience::Developer),
        (Audience::Developer, Toggled::True, Audience::Player),
    ] {
        let mut model = running(&EMPTY);
        model.audience = audience;
        let mut script = UiScript::default();
        let closed = script.frame(model, []);
        script.frame(model, [closed.click("Help")]);
        let menu = script.frame(model, []);
        let (_, item) = menu.node(Role::MenuItemCheckBox, "Developer tools");
        assert_eq!(item.toggled(), Some(toggled), "{audience:?}");
        let clicked = script.frame(model, [menu.click("Developer tools")]);
        assert_eq!(clicked.output.commands, [ShellCommand::SetAudience(next)]);
    }
}

/// The first-run screen asks "How will you use `TopEmu`?" beside Add folder,
/// with Play games preselected.
#[test]
fn first_run_asks_how_topemu_will_be_used() {
    let mut script = UiScript::default();
    let idle = ShellModel::default();
    let first = script.frame(idle, []);
    first.node(Role::Button, "Add folder…");
    first.text("How will you use TopEmu?");
    first.node(Role::RadioButton, "Play games");
    let (id, _) = first.node(Role::RadioButton, "Make or debug games");
    let chosen = script.frame(
        idle,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    assert_eq!(
        chosen.output.commands,
        [ShellCommand::SetAudience(Audience::Developer)]
    );
}

/// A compare left open across a Developer to Player switch keeps its
/// screens, pause, slots and Leave, but loses rewinding one field and frame
/// stepping, as the Debug menu does.
#[test]
fn the_player_compare_column_has_no_rewind_or_frame_step() {
    use top_ui::shell::{CompareCommand, CompareModel, CompareSide};
    const STEPPING: [&str; 4] = [
        "Screen 1: Rewind (hold)",
        "Screen 1: Step ahead one frame",
        "Screen 2: Rewind (hold)",
        "Screen 2: Step ahead one frame",
    ];
    let side = |title: &str| CompareSide {
        title: title.into(),
        system: "Mega Drive".into(),
        can_rewind: true,
        slot_ready: true,
        ..CompareSide::default()
    };
    let mut script = UiScript::default();
    script.shell.set_compare(Some(CompareModel {
        sides: [side("Port A"), side("Port B")],
        ..CompareModel::default()
    }));
    let developer = running(&EMPTY);
    let player = ShellModel {
        audience: Audience::Player,
        ..developer
    };

    let state = script.frame(developer, []);
    for name in STEPPING {
        state.node(Role::Button, name);
    }

    let state = script.frame(player, []);
    for name in STEPPING {
        assert!(state.find(Role::Button, name).is_none(), "{name}");
    }
    for name in [
        "Screen 1: takes the controllers and audio",
        "Screen 2: give it the controllers and audio",
        "Screen 1: Pause",
        "Screen 2: Pause",
    ] {
        state.node(Role::Button, name);
    }
    let left = script.frame(player, [state.click("Leave compare: close screen 2")]);
    assert_eq!(
        left.output.commands,
        [ShellCommand::Compare(CompareCommand::Leave)]
    );
}

/// UX-A2 (#1033, plan r3 §2.2 M7): a command on both the toolbar and a
/// menu has one name. A menu item that opens a window adds an ellipsis.
#[test]
fn toolbar_and_menus_name_shared_commands_alike() {
    for paused in [false, true] {
        let mut model = running(&EMPTY);
        model.game.as_mut().unwrap().paused = paused;
        let toolbar = UiScript::default().frame(model, []);
        let game = menu_of(model, "Game", |_| {});
        let view = menu_of(model, "View", |_| {});
        let session = if paused { "Resume" } else { "Pause" };
        for (label, menu) in [
            ("Open game", &game),
            (session, &game),
            ("Reset", &game),
            ("Stop", &game),
            ("Rewind", &game),
            ("Fast-forward", &game),
            ("Screenshot", &game),
            ("Load state", &game),
            ("Save state", &game),
            ("Fullscreen", &view),
        ] {
            toolbar.node(Role::Button, label);
            assert!(
                menu.find(Role::MenuItem, label)
                    .or_else(|| menu.find(Role::MenuItem, &format!("{label}…")))
                    .is_some(),
                "the menu does not name {label:?} as the toolbar does"
            );
        }
        // One Screenshot item: in Game, not in View or Tools (M8).
        assert!(view.find(Role::MenuItem, "Screenshot").is_none());
        let tools = menu_of(model, "Tools", |_| {});
        assert!(tools.find(Role::MenuItem, "Screenshot").is_none());
    }
}

/// UX-A2 (#1033, M1 and M3): one Game menu, whose BIOS-only boots sit
/// under Start console without a game and send the commands the old
/// "(no disc)" items sent.
#[test]
fn game_menu_starts_a_console_without_a_game() {
    let model = ShellModel::default();
    let mut script = UiScript::default();
    let closed = script.frame(model, []);
    assert_eq!(
        closed
            .tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Button && node.label() == Some("Game"))
            .count(),
        1,
        "exactly one Game menu"
    );
    assert!(closed.find(Role::Button, "System").is_none_or(|(_, node)| {
        // The library table's System column, not a menu.
        node.has_popup().is_none()
    }));
    for (label, command) in [
        ("Mega LD (USA)", ShellCommand::OpenMegaLd { japan: false }),
        ("Mega LD (Japan)", ShellCommand::OpenMegaLd { japan: true }),
        ("Neo Geo CD", ShellCommand::OpenNeoGeoCd),
        ("3DO (no disc)", ShellCommand::OpenTdo),
        (
            "Atari XEGS (built-in game)",
            ShellCommand::OpenXegs { basic: false },
        ),
        ("Atari XEGS (BASIC)", ShellCommand::OpenXegs { basic: true }),
    ] {
        let mut script = UiScript::default();
        let closed = script.frame(model, []);
        script.frame(model, [closed.click("Game")]);
        let menu = script.frame(model, []);
        assert!(menu.find(Role::MenuItem, "Mega LD (no disc)").is_none());
        let submenu = menu
            .tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Start console without a game"))
            .unwrap()
            .0;
        script.frame(
            model,
            [UiEvent::Accessibility(ActionRequest {
                action: Action::Click,
                target_node: submenu,
                target_tree: TreeId::ROOT,
                data: None,
            })],
        );
        let open = script.frame(model, []);
        let chosen = script.frame(model, [open.click(label)]);
        assert_eq!(chosen.output.commands, [command], "{label}");
    }
}

/// Whether any node is named or valued `text`, whatever its role: a chip
/// with a command is a button, a plain chip a label.
fn shows(state: &State, text: &str) -> bool {
    state
        .tree
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some(text) || node.value() == Some(text))
}

/// UX-A3 (plan r3 §2.1 F1–F2): the Player view's toolbar is off while a
/// game runs and back once it is paused; the Developer view keeps it.
#[test]
fn player_toolbar_is_off_while_playing() {
    let mut script = UiScript::default();
    let developer = running(&EMPTY);
    let mut player = ShellModel {
        audience: Audience::Player,
        ..developer
    };
    let playing = script.frame(player, []);
    assert!(playing.find(Role::Toolbar, "Emulator commands").is_none());
    for title in ["Pause", "Reset", "Stop", "Screenshot", "Save state"] {
        assert!(playing.find(Role::Button, title).is_none(), "{title}");
    }

    player.game.as_mut().unwrap().paused = true;
    let paused = script.frame(player, []);
    paused.node(Role::Toolbar, "Emulator commands");
    assert!(!paused.node(Role::Button, "Resume").1.is_disabled());

    let shown = script.frame(developer, []);
    shown.node(Role::Toolbar, "Emulator commands");
    assert!(!shown.node(Role::Button, "Pause").1.is_disabled());
    shown.node(Role::Button, "Game");
}

/// UX-A3 (F2): while a game runs in the Player view the menu bar steps
/// aside. It shows for a moment when play starts, comes back at the top
/// edge, stays while a menu is open or Alt is held, and never moves the
/// picture. With reduced motion it comes and goes at once, and a hidden
/// bar asks for no repaints.
#[test]
fn player_menu_bar_hides_during_play_and_returns_at_the_top_edge() {
    let mut script = UiScript {
        surface: Some((SIZE, 1.)),
        ..Default::default()
    };
    let mut model = running(&EMPTY);
    model.audience = Audience::Player;
    model.motion = top_ui::motion::Motion::REDUCED;

    let start = script.frame(model, []);
    start.node(Role::Button, "Game");
    let picture = start.output.video_rect;
    assert!(picture.is_some());
    // Lingering, the bar asks for one repaint when it is due to leave.
    let lingering = script.frame(model, []);
    lingering.node(Role::Button, "Game");
    assert!(lingering.repaint_after <= Duration::from_secs(2));

    script.tick += 150;
    let hidden = script.frame(model, []);
    assert!(hidden.find(Role::Button, "Game").is_none());
    assert_eq!(hidden.output.video_rect, picture, "the picture stays put");
    let still = script.frame(model, []);
    assert!(still.find(Role::Button, "Game").is_none());
    assert!(
        still.repaint_after >= Duration::from_secs(1),
        "no continuous repaints: {:?}",
        still.repaint_after
    );

    // The pointer at the top edge brings it back over the picture.
    let edge = script.frame(model, [UiEvent::PointerMoved([12., 1.])]);
    edge.node(Role::Button, "Game");
    assert_eq!(edge.output.video_rect, picture, "the bar is laid over it");

    // An open menu keeps it, wherever the pointer goes.
    script.frame(model, [edge.click("Game")]);
    script.tick += 150;
    let menu = script.frame(model, [UiEvent::PointerMoved([12., 300.])]);
    menu.node(Role::Button, "Game");
    menu.node(Role::MenuItem, "Pause");
    script.press(model, Key::Escape);
    script.tick += 150;
    let closed = script.frame(model, []);
    assert!(closed.find(Role::Button, "Game").is_none());

    // Alt, as a keyboard user's way in, shows it too.
    let alt = script.frame(model, [UiEvent::ModifiersChanged(Modifiers::ALT)]);
    alt.node(Role::Button, "Game");
    script.frame(model, [UiEvent::ModifiersChanged(Modifiers::NONE)]);
    script.tick += 150;
    assert!(script.frame(model, []).find(Role::Button, "Game").is_none());

    // Paused, and in the Developer view, every bar stays.
    script.tick += 150;
    let mut paused = model;
    paused.game.as_mut().unwrap().paused = true;
    let shown = script.frame(paused, []);
    shown.node(Role::Button, "Game");
    shown.node(Role::Toolbar, "Emulator commands");
    let developer = ShellModel {
        audience: Audience::Developer,
        ..model
    };
    script.tick += 150;
    let shown = script.frame(developer, []);
    shown.node(Role::Button, "Game");
    shown.node(Role::Toolbar, "Emulator commands");
}

/// View → Toolbar from wherever the player is: brings the menu bar back at
/// the top edge, checks the item's tick, clicks it when asked to, and leaves
/// with the menu closed and the pointer off the bars.
#[allow(clippy::large_types_passed_by_value)] // Test driver mirrors the shell’s by-value model.
fn toolbar_item(script: &mut UiScript, model: ShellModel<'_>, ticked: bool, click: bool) {
    use egui::accesskit::Toggled;
    let bar = script.frame(model, [UiEvent::PointerMoved([400., 1.])]);
    script.frame(model, [bar.click("View")]);
    let menu = script.frame(model, []);
    let item = menu.node(Role::MenuItemCheckBox, "Toolbar").1;
    assert_eq!(item.toggled(), Some(Toggled::from(ticked)));
    if click {
        script.frame(model, [menu.click("Toolbar")]);
    } else {
        script.press(model, Key::Escape);
    }
    script.frame(model, [UiEvent::PointerMoved([400., 400.])]);
    script.tick += 150;
}

/// #2120: quiet play is the default, and the toolbar shows during play once
/// the player asks for it, in a room of its own above the picture. The menu
/// item's tick is what is on screen in each place.
#[test]
fn player_asks_for_the_toolbar_during_play() {
    let mut script = UiScript {
        surface: Some((SIZE, 1.)),
        ..Default::default()
    };
    let shown = |state: &State| state.find(Role::Toolbar, "Emulator commands").is_some();
    let mut playing = running(&EMPTY);
    playing.audience = Audience::Player;
    playing.motion = top_ui::motion::Motion::REDUCED;
    let mut paused = playing;
    paused.game.as_mut().unwrap().paused = true;
    let library = ShellModel {
        game: None,
        ..playing
    };
    let developer = ShellModel {
        audience: Audience::Developer,
        ..playing
    };

    // Never asked: no toolbar and no tick, though the library has both.
    assert!(shown(&script.frame(library, [])));
    toolbar_item(&mut script, library, true, false);
    let quiet = script.frame(playing, []);
    assert!(!shown(&quiet));
    toolbar_item(&mut script, playing, false, true);

    // Asked for: the picture and the game's input start below it, and the
    // menu bar still steps aside.
    let asked = script.frame(playing, []);
    assert!(shown(&asked));
    assert!(!asked.node(Role::Button, "Pause").1.is_disabled());
    assert!(asked.find(Role::Button, "View").is_none());
    let game = asked.output.game_rect.unwrap();
    let button = asked.node(Role::Button, "Pause").1.bounds().unwrap();
    assert!(f64::from(game.y) >= button.y1);
    assert!(asked.output.video_rect.unwrap().y >= game.y);
    // The menu bar comes back without moving the picture.
    let revealed = script.frame(playing, [UiEvent::PointerMoved([400., 1.])]);
    revealed.node(Role::Button, "View");
    assert_eq!(revealed.output.video_rect, asked.output.video_rect);
    script.frame(playing, [UiEvent::PointerMoved([400., 400.])]);

    // It holds through a pause, the library and the next game.
    assert!(shown(&script.frame(paused, [])));
    assert!(shown(&script.frame(library, [])));
    assert!(shown(&script.frame(playing, [])));

    // Turned off again: quiet play, with the library's toolbar untouched.
    toolbar_item(&mut script, playing, true, true);
    assert!(!shown(&script.frame(playing, [])));
    toolbar_item(&mut script, playing, false, false);
    assert!(shown(&script.frame(library, [])));
    assert!(shown(&script.frame(paused, [])));

    // The Developer view follows its own choice, playing or not.
    assert!(shown(&script.frame(developer, [])));
    toolbar_item(&mut script, developer, true, true);
    assert!(!shown(&script.frame(developer, [])));
    assert!(!script.shell.library.view.toolbar_in_play);
    toolbar_item(&mut script, developer, false, true);
    assert!(shown(&script.frame(developer, [])));
    assert!(!shown(&script.frame(playing, [])));
}

/// #2120: over a paused game the choice holds for play too, so a toolbar
/// turned on there stays on Resume, and one the player keeps during play
/// does not leave on Pause when the library's is off.
#[test]
fn a_toolbar_choice_over_a_paused_game_holds_on_resume() {
    let mut script = UiScript::default();
    let shown = |state: &State| state.find(Role::Toolbar, "Emulator commands").is_some();
    let mut playing = running(&EMPTY);
    playing.audience = Audience::Player;
    playing.motion = top_ui::motion::Motion::REDUCED;
    let mut paused = playing;
    paused.game.as_mut().unwrap().paused = true;

    script.shell.library.view.toolbar = false;
    script.shell.library.view.toolbar_in_play = true;
    assert!(shown(&script.frame(playing, [])));
    assert!(shown(&script.frame(paused, [])));
    toolbar_item(&mut script, paused, true, true);
    assert!(!shown(&script.frame(paused, [])));
    assert!(!shown(&script.frame(playing, [])));
    toolbar_item(&mut script, paused, false, true);
    assert!(shown(&script.frame(paused, [])));
    assert!(shown(&script.frame(playing, [])));
}

/// #2120: the palette's command is the same choice, both ways.
#[test]
fn the_palette_shows_and_hides_the_toolbar_during_play() {
    let mut script = UiScript::default();
    let model = ShellModel {
        audience: Audience::Player,
        ..running(&EMPTY)
    };
    script.frame(model, []);
    for expected in [true, false] {
        script.frame(model, palette_events());
        script.frame(model, []);
        script.frame(model, [UiEvent::Text("toolbar".into())]);
        script.press(model, Key::Enter);
        let state = script.frame(model, []);
        assert_eq!(
            state.find(Role::Toolbar, "Emulator commands").is_some(),
            expected
        );
        assert!(script.shell.library.view.toolbar);
    }
}

/// #2120: a click on the bare part of the revealed menu bar is the bar's,
/// never that of the toolbar button hidden under it.
#[test]
fn the_revealed_menu_bar_shields_the_toolbar_under_it() {
    use egui::PointerButton;
    let mut script = UiScript {
        surface: Some((SIZE, 1.)),
        ..Default::default()
    };
    let mut model = running(&EMPTY);
    model.audience = Audience::Player;
    model.motion = top_ui::motion::Motion::REDUCED;
    script.shell.library.view.toolbar_in_play = true;
    script.frame(model, []);
    script.tick += 150;
    let click = |script: &mut UiScript, pos| {
        script.frame(model, [UiEvent::PointerMoved(pos)]);
        let mut commands = Vec::new();
        for pressed in [true, false] {
            let button = UiEvent::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            commands.extend(script.frame(model, [button]).output.commands);
        }
        commands
    };
    let state = script.frame(model, []);
    assert!(state.find(Role::Button, "View").is_none());
    let button = state
        .node(Role::Button, "Open settings")
        .1
        .bounds()
        .unwrap();
    #[allow(clippy::cast_possible_truncation)] // Window coordinates.
    let (x, top) = (
        f64::midpoint(button.x0, button.x1) as f32,
        button.y0 as f32 + 8.,
    );

    // With the menu bar away, the button's top acts.
    assert_eq!(click(&mut script, [x, top]), [ShellCommand::OpenSettings]);
    // Revealed, the bar covers it there and keeps the click.
    let bar = script.frame(model, [UiEvent::PointerMoved([x, 1.])]);
    let menus = bar.node(Role::Button, "Help").1.bounds().unwrap();
    assert!(menus.x1 < f64::from(x) && menus.y1 > f64::from(top));
    assert!(click(&mut script, [x, top]).is_empty());
}

/// #2120: fullscreen reveals both bars whatever the choice, so its item is
/// ticked and locked, and the palette does not offer the command there.
#[test]
fn fullscreen_keeps_its_own_toolbar_rule() {
    use egui::accesskit::Toggled;
    use top_ui::shell::PaletteAction;
    let mut script = UiScript::default();
    let model = ShellModel {
        audience: Audience::Player,
        fullscreen: true,
        ..running(&EMPTY)
    };
    for asked in [false, true] {
        script.shell.library.view.toolbar_in_play = asked;
        let away = script.frame(model, [UiEvent::PointerMoved([400., 400.])]);
        let away = if asked { script.frame(model, []) } else { away };
        assert!(away.find(Role::Toolbar, "Emulator commands").is_none());
        script.frame(model, [UiEvent::PointerMoved([400., 1.])]);
        let edge = script.frame(model, []);
        edge.node(Role::Toolbar, "Emulator commands");
        script.frame(model, [edge.click("View")]);
        let menu = script.frame(model, []);
        let item = menu.node(Role::MenuItemCheckBox, "Toolbar").1;
        assert_eq!(item.toggled(), Some(Toggled::True));
        assert!(item.is_disabled());
        assert_eq!(
            item.description(),
            Some("Fullscreen always shows the toolbar with the menu bar.")
        );
        script.press(model, Key::Escape);
    }
    let offered = script
        .shell
        .palette_entries(&model, false)
        .into_iter()
        .find(|entry| entry.action == PaletteAction::ToggleToolbar)
        .unwrap();
    assert!(!offered.enabled);
}

/// UX-A3 (F3): the Player view's status bar lists only what is abnormal
/// or active. The Developer view keeps every reading.
#[test]
#[allow(clippy::too_many_lines)] // Checks each exception chip in Player view.
fn player_status_bar_lists_only_exceptions() {
    use top_ui::achievements::{AchievementsState, StatusPill};
    let healthy_board = BoardReading {
        short: "SRAM",
        full: "SRAM, battery backed",
        source: BoardSource::Header,
        console: None,
        tape: None,
        pocket: false,
        neogeo: None,
    };
    let doubtful_board = BoardReading {
        source: BoardSource::Unverified,
        ..healthy_board
    };
    let mut developer = running(&EMPTY);
    developer.status.video_backend = Some("OpenGL");
    developer.status.speed = Some(SpeedReading {
        ratio: 0.996,
        band: SpeedBand::Full,
    });
    developer.status.audio = Some(AudioState {
        band: AudioBand::Dynamic,
        muted: false,
    });
    developer.status.board = Some(&healthy_board);
    developer.status.rewind_fields = 600;
    developer.status.rewind_seconds = Some(10.);
    let healthy = [
        "Speed 100 %",
        "Video OpenGL",
        "Audio on",
        "Slot 1",
        "Board SRAM · Inferred from header",
        "Rewind 10.0 s",
    ];
    let mut script = UiScript::default();
    let all = script.frame(developer, []);
    for text in healthy {
        assert!(shows(&all, text), "the Developer view shows {text}");
    }
    let mut player = ShellModel {
        audience: Audience::Player,
        ..developer
    };
    let quiet = script.frame(player, []);
    for text in healthy {
        assert!(!shows(&quiet, text), "the Player view hides {text}");
    }
    assert!(!shows(&quiet, "Ready"));

    // Each exception shows in the Player view.
    player.status.speed = Some(SpeedReading {
        ratio: 0.94,
        band: SpeedBand::Slow,
    });
    player.status.audio = Some(AudioState {
        band: AudioBand::Muted,
        muted: true,
    });
    player.status.save_failures = 1;
    player.status.shader_off = Some("The shader cannot keep up.");
    player.status.fired_hacks = &[("HACK-0004", "Mid-line display transition")];
    player.status.board = Some(&doubtful_board);
    let pill = StatusPill {
        state: AchievementsState::Softcore,
        rich_presence: None,
        detail: None,
    };
    player.status.achievements = Some(&pill);
    let degraded = script.frame(player, []);
    for text in [
        "Speed 94 %",
        "Audio muted",
        "Save RAM: 1 failed write",
        "Shader off",
        "Accuracy workaround",
        "Board SRAM · Unverified",
        "RA: Softcore",
    ] {
        assert!(shows(&degraded, text), "the Player view shows {text}");
    }
    for text in ["Video OpenGL", "Slot 1", "Rewind 10.0 s"] {
        assert!(!shows(&degraded, text), "{text}");
    }

    // Fast-forward, rewinding and a pause are active states.
    player.status.save_failures = 0;
    player.status.fast_forward = Some(Some(4));
    assert!(shows(&script.frame(player, []), "FF ×4"));
    player.status.fast_forward = None;
    player.status.rewinding = true;
    assert!(shows(&script.frame(player, []), "Rewinding 10.0 s"));
    player.status.rewinding = false;
    player.game.as_mut().unwrap().paused = true;
    assert!(shows(&script.frame(player, []), "Paused"));

    // Idle, the Player view counts the library instead of "Ready".
    let idle = ShellModel {
        audience: Audience::Player,
        ..ShellModel::default()
    };
    let mut script = UiScript::default();
    let empty = script.frame(idle, []);
    assert!(shows(&empty, "No games"));
    assert!(!shows(&empty, "Ready"));
    populate_library(&mut script.shell.library);
    let listed = script.frame(idle, []);
    let (_, count) = listed
        .tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == Role::Label && node.description() == Some("No game is running.")
        })
        .expect("the idle chip");
    let label = count.label().or(count.value()).unwrap();
    assert!(label.ends_with(" games") && label != "No games", "{label}");
    script
        .shell
        .library
        .set_scan_progress(Some("Scanning 2 of 9 files".into()));
    let scanning = script.frame(idle, []);
    assert!(shows(&scanning, "Scanning 2 of 9 files"));
    // The scan replaces the count (the library's own header keeps its).
    assert!(!scanning.tree.nodes.iter().any(|(_, node)| {
        node.role() == Role::Label && node.description() == Some("No game is running.")
    }));
    // The Developer view still says "Ready".
    script.shell.library.set_scan_progress(None);
    let developer_idle = ShellModel {
        audience: Audience::Developer,
        ..ShellModel::default()
    };
    assert!(shows(&script.frame(developer_idle, []), "Ready"));
}

/// UX-A3 (F4): Save without a completed picture is offered wherever the
/// host can queue it for the next field. Only the Developer view's stop
/// inside a field refuses it with the Advance frame reason.
#[test]
fn save_without_a_picture_is_offered_outside_a_developer_stop() {
    let developer = running(&EMPTY);
    let mut player = ShellModel {
        audience: Audience::Player,
        ..developer
    };
    let game = player.game.as_mut().unwrap();
    game.paused = true;
    game.slot_ready = false;
    let mut script = UiScript::default();
    let paused = script.frame(player, []);
    let (_, save) = paused.node(Role::Button, "Save state");
    assert!(!save.is_disabled());
    assert_ne!(save.description(), Some(SAVE_NEEDS_PICTURE));
    assert_eq!(
        script
            .frame(player, [paused.click("Save state")])
            .output
            .commands,
        [ShellCommand::SaveSlot(slot(1))]
    );
    let picker = script.open_picker(player);
    let (_, save) = picker.node(Role::Button, "Save");
    assert!(!save.is_disabled());
    picker.no_text(SAVE_NEEDS_PICTURE_IN_PICKER);

    // Running in the Developer view, the next field comes on its own.
    let mut running_dev = developer;
    running_dev.game.as_mut().unwrap().slot_ready = false;
    let mut script = UiScript::default();
    let shown = script.frame(running_dev, []);
    assert!(!shown.node(Role::Button, "Save state").1.is_disabled());

    // Paused after a load in the Developer view: no debugger stop, so the
    // save is offered and the host queues it.
    let mut loaded = running_dev;
    loaded.game.as_mut().unwrap().paused = true;
    let shown = script.frame(loaded, []);
    let (_, save) = shown.node(Role::Button, "Save state");
    assert!(!save.is_disabled());
    assert_ne!(save.description(), Some(SAVE_NEEDS_PICTURE));
    assert_eq!(
        script
            .frame(loaded, [shown.click("Save state")])
            .output
            .commands,
        [ShellCommand::SaveSlot(slot(1))]
    );

    // Stopped inside a field in the Developer view: refused, with why.
    let mut stopped = loaded;
    stopped.game.as_mut().unwrap().debug_stop = true;
    let shown = script.frame(stopped, []);
    let (_, save) = shown.node(Role::Button, "Save state");
    assert!(save.is_disabled());
    assert_eq!(save.description(), Some(SAVE_NEEDS_PICTURE));
}

/// A screen reader's click on the node with exactly this role and name.
fn click_role(state: &State, role: Role, name: &str) -> UiEvent {
    let (target_node, node) = state.node(role, name);
    assert!(node.supports_action(Action::Click), "{name}");
    UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_node,
        target_tree: TreeId::ROOT,
        data: None,
    })
}

/// One press of a controller action, as the pad router sends it.
fn pad_press(action: top_ui::PadAction) -> UiEvent {
    UiEvent::PadAction(top_ui::PadActionEvent {
        device: top_ui::PadDeviceId(0),
        glyphs: top_ui::PadGlyphSet::Xbox,
        action,
        repeat: false,
        pressed: true,
    })
}

/// UX-A4: the quick menu lists its eight items in order, waits for the
/// pause to be acknowledged, skips what cannot be used, and answers the
/// keyboard and the controller alike. A pad press that also arrives as the
/// keyboard adapter's key moves once.
#[test]
#[allow(clippy::too_many_lines)] // Exercises keys, pad actions, and focus flow.
fn quick_menu_lists_its_items_and_follows_keys_and_pads() {
    use top_ui::{
        PadAction,
        shell::{QuickMenuItem, QuickMenuModel},
    };
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.game.as_mut().unwrap().paused = true;
    model.quick_menu = Some(QuickMenuModel {
        ready: false,
        save_queued: false,
    });
    script.frame(model, []);
    let pausing = script.frame(model, []);
    pausing.text("Pausing the game…");
    assert!(pausing.find(Role::MenuItem, "Resume").is_none());
    // Escape resumes even before the pause is acknowledged.
    assert_eq!(
        script.press(model, Key::Escape).output.commands,
        [ShellCommand::CloseQuickMenu]
    );

    model.quick_menu = Some(QuickMenuModel {
        ready: true,
        save_queued: false,
    });
    let shown = script.frame(model, []);
    assert_eq!(
        QuickMenuItem::ALL.map(QuickMenuItem::label),
        [
            "Resume",
            "Save state",
            "Load state",
            "Rewind",
            "Reset",
            "Keypad",
            "Type in the game",
            "Type in the game",
            "Console controls",
            "Controls",
            "Settings",
            "Back to library"
        ]
    );
    // Keypad and Console are listed only for a machine that has them.
    for item in QuickMenuItem::ALL {
        if item.optional() {
            assert!(shown.find(Role::MenuItem, &item.label()).is_none());
        } else {
            shown.node(Role::MenuItem, &item.label());
        }
    }
    assert_eq!(
        shown.node(Role::MenuItem, "Resume").1.is_selected(),
        Some(true)
    );
    // No saved slot and no rewind history.
    assert!(shown.node(Role::MenuItem, "Load state").1.is_disabled());
    assert!(shown.node(Role::MenuItem, "Rewind").1.is_disabled());
    // The hints name each control by position for a screen reader.
    shown.text("South button: Select");
    shown.text("East button: Resume");

    let moved = script.frame(
        model,
        [
            key_event(Key::ArrowDown, true),
            pad_press(PadAction::Down),
            key_event(Key::ArrowDown, false),
        ],
    );
    assert_eq!(
        moved.node(Role::MenuItem, "Save state").1.is_selected(),
        Some(true),
        "one press, one step"
    );
    let skipped = script.frame(model, [pad_press(PadAction::Down)]);
    assert_eq!(
        skipped.node(Role::MenuItem, "Reset").1.is_selected(),
        Some(true),
        "Load state and Rewind are skipped"
    );
    assert_eq!(
        script
            .frame(model, [pad_press(PadAction::Confirm)])
            .output
            .commands,
        [ShellCommand::Reset, ShellCommand::CloseQuickMenu]
    );
    script.press(model, Key::ArrowUp);
    assert_eq!(
        script.press(model, Key::Enter).output.commands,
        [ShellCommand::SaveSlot(slot(1))],
        "the menu stays for the save"
    );
    // Guide, East and Escape resume.
    for action in [PadAction::QuickMenu, PadAction::Back] {
        assert_eq!(
            script.frame(model, [pad_press(action)]).output.commands,
            [ShellCommand::CloseQuickMenu],
            "{action:?}"
        );
    }
    assert_eq!(
        script.press(model, Key::Escape).output.commands,
        [ShellCommand::CloseQuickMenu]
    );
    // The desktop sidebar releases the menu pause.
    let shown = script.frame(model, []);
    let settings = script.frame(model, [click_role(&shown, Role::MenuItem, "Settings")]);
    assert_eq!(
        settings.output.commands,
        [ShellCommand::CloseQuickMenu, ShellCommand::OpenSettings]
    );
    assert!(settings.output.settings_opener.is_some());
    let shown = script.frame(model, []);
    assert_eq!(
        script
            .frame(
                model,
                [click_role(&shown, Role::MenuItem, "Back to library")]
            )
            .output
            .commands,
        [ShellCommand::BackToLibrary]
    );
    // A window the host draws later keeps the keys.
    model.host_overlay = true;
    assert!(script.press(model, Key::Escape).output.commands.is_empty());
    model.host_overlay = false;
    // A save waiting for the next field is named.
    model.quick_menu = Some(QuickMenuModel {
        ready: true,
        save_queued: true,
    });
    script.frame(model, []).text("Saving when the game resumes");
}

/// UX-A4: Escape and Guide open the quick menu over a game in front, after
/// an open menu, a host window and capture mode have had them.
#[test]
fn escape_and_guide_open_the_quick_menu_after_whatever_is_open() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    assert_eq!(
        script.press(model, Key::Escape).output.commands,
        [ShellCommand::OpenQuickMenu]
    );
    assert_eq!(
        script
            .frame(model, [pad_press(top_ui::PadAction::QuickMenu)])
            .output
            .commands,
        [ShellCommand::OpenQuickMenu]
    );
    // An open menu takes Escape.
    let shown = script.frame(model, []);
    script.frame(model, [shown.click("Game")]);
    script.frame(model, []);
    assert!(script.press(model, Key::Escape).output.commands.is_empty());
    script.frame(model, []);
    // So does a host window.
    model.host_overlay = true;
    assert!(script.press(model, Key::Escape).output.commands.is_empty());
    model.host_overlay = false;
    // The library in front has no quick menu.
    model.background = Some("Aurora Circuit");
    assert!(script.press(model, Key::Escape).output.commands.is_empty());
}

/// UX-A4: Back to library keeps the game in the model and draws the
/// library with a "Now playing" strip whose Resume and Stop act on it.
#[test]
fn back_to_library_shows_the_now_playing_strip() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    let shown = script.frame(model, []);
    script.frame(model, [shown.click("Game")]);
    let menu = script.frame(model, []);
    assert_eq!(
        script
            .frame(
                model,
                [click_role(&menu, Role::MenuItem, "Back to library")]
            )
            .output
            .commands,
        [ShellCommand::BackToLibrary]
    );

    model.game.as_mut().unwrap().paused = true;
    model.background = Some("Aurora Circuit");
    script.frame(model, []);
    let library = script.frame(model, []);
    library.node(Role::Group, "Now playing: Aurora Circuit");
    library.text("Aurora Circuit");
    assert_eq!(library.output.video_rect, None, "the picture is hidden");
    assert_eq!(library.output.game_rect, None);
    // The session's keys stay with the game it belongs to.
    assert!(script.press(model, Key::P).output.commands.is_empty());
    let library = script.frame(model, []);
    assert_eq!(
        script
            .frame(model, [click_role(&library, Role::Button, "Resume")])
            .output
            .commands,
        [ShellCommand::ReturnToGame]
    );
    let library = script.frame(model, []);
    assert_eq!(
        script
            .frame(model, [click_role(&library, Role::Button, "Stop")])
            .output
            .commands,
        [ShellCommand::CloseGame]
    );
    let library = script.frame(model, []);
    script.frame(model, [library.click("Game")]);
    let menu = script.frame(model, []);
    assert!(menu.find(Role::MenuItem, "Back to library").is_none());
    assert_eq!(
        script
            .frame(model, [click_role(&menu, Role::MenuItem, "Return to game")])
            .output
            .commands,
        [ShellCommand::ReturnToGame]
    );
}

/// UX-A4: Reset has no default key, so Tab is free; Fullscreen is F11, and
/// Alt+Enter (and Ctrl+Cmd+F on macOS) besides, unless an action holds it.
#[test]
fn reset_is_unbound_and_fullscreen_is_f11_or_alt_enter() {
    use top_ui::shell::{Hotkeys, fullscreen_aliases};
    let defaults = Hotkeys::default();
    assert_eq!(defaults.binding(Hotkey::Reset), None);
    assert_eq!(
        defaults.binding(Hotkey::Fullscreen),
        Some(KeyboardShortcut::new(Modifiers::NONE, Key::F11))
    );
    let tab = KeyboardShortcut::new(Modifiers::NONE, Key::Tab);
    assert_eq!(defaults.action(tab), None);
    let alt_enter = KeyboardShortcut::new(Modifiers::ALT, Key::Enter);
    assert!(fullscreen_aliases().contains(&alt_enter));
    assert_eq!(
        fullscreen_aliases().len(),
        if cfg!(target_os = "macos") { 2 } else { 1 }
    );

    let mut script = UiScript::default();
    let model = running(&EMPTY);
    assert!(script.press(model, Key::Tab).output.commands.is_empty());
    assert_eq!(
        script.press(model, Key::F11).output.commands,
        [ShellCommand::ToggleFullscreen]
    );
    let alt = |pressed| UiEvent::Key {
        key: Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::ALT,
    };
    assert_eq!(
        script.frame(model, [alt(true), alt(false)]).output.commands,
        [ShellCommand::ToggleFullscreen]
    );
    // A binding wins over the alias.
    script
        .shell
        .hotkeys
        .bind(Hotkey::Screenshot, Some(alt_enter))
        .unwrap();
    assert_eq!(
        script.frame(model, [alt(true), alt(false)]).output.commands,
        [ShellCommand::Screenshot]
    );
}

#[test]
fn fullscreen_keys_still_work_with_the_game_behind_the_library() {
    let mut script = UiScript::default();
    let mut model = running(&EMPTY);
    model.game.as_mut().unwrap().paused = true;
    model.background = Some("Aurora Circuit");
    model.fullscreen = true;
    script.frame(model, []);
    script.frame(model, []);
    assert_eq!(
        script.press(model, Key::F11).output.commands,
        [ShellCommand::ToggleFullscreen],
        "Back to library from fullscreen must not trap the player"
    );
    let alt = |pressed| UiEvent::Key {
        key: Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::ALT,
    };
    assert_eq!(
        script.frame(model, [alt(true), alt(false)]).output.commands,
        [ShellCommand::ToggleFullscreen]
    );
    // The session's own keys stay with the game.
    assert!(script.press(model, Key::P).output.commands.is_empty());
}

/// Ctrl+K, or ⌘K on macOS, as the platform reports it.
fn palette_events() -> [UiEvent; 2] {
    [
        UiEvent::Key {
            key: Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        },
        UiEvent::Key {
            key: Key::K,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        },
    ]
}

fn palette_actions(shell: &Shell, model: &ShellModel<'_>) -> Vec<top_ui::shell::PaletteAction> {
    shell
        .palette_entries(model, false)
        .into_iter()
        .map(|entry| entry.action)
        .collect()
}

/// The palette's catalogue follows the one Audience gate (UX-A6): the
/// Player view lists exactly its commands, the Developer view every one
/// of them and the developer commands besides.
#[test]
#[allow(clippy::too_many_lines)] // Asserts exact Player/Developer command sets.
fn the_palette_lists_exactly_the_commands_of_the_view() {
    use top_ui::{
        debugger::DebuggerPreset,
        shell::{PaletteAction as A, PaletteSection},
        vdp::Viewer,
    };
    let shell = Shell::default();
    let player = ShellModel {
        audience: Audience::Player,
        ..running(&EMPTY)
    };
    let developer = running(&EMPTY);
    let slot = SlotNumber::default();
    let c = A::Command;
    let player_list = vec![
        c(ShellCommand::OpenGame),
        c(ShellCommand::OpenWithLibretroCore),
        c(ShellCommand::OpenTape),
        c(ShellCommand::LinkGameBoys),
        c(ShellCommand::LinkAtariLynxes),
        c(ShellCommand::LinkGameBoyAdvances),
        c(ShellCommand::LinkGameGears(None)),
        c(ShellCommand::TogglePause),
        c(ShellCommand::Reset),
        c(ShellCommand::RewindField),
        c(ShellCommand::ToggleFastForward),
        c(ShellCommand::SaveSlot(slot)),
        c(ShellCommand::LoadSlot(slot)),
        c(ShellCommand::OpenAchievements),
        c(ShellCommand::Screenshot),
        c(ShellCommand::BackToLibrary),
        c(ShellCommand::CloseGame),
        c(ShellCommand::Quit),
        c(ShellCommand::OpenSettings),
        c(ShellCommand::OpenControls),
        c(ShellCommand::OpenBios),
        c(ShellCommand::OpenLibretroSettings),
        c(ShellCommand::OpenGameSettings),
        c(ShellCommand::RefreshLibrary),
        A::ToggleToolbar,
        A::ToggleCheats,
        c(ShellCommand::ToggleFullscreen),
        c(ShellCommand::EnterLivingRoom),
        A::HideInterface,
        c(ShellCommand::SetIntegerScaling(true)),
        c(ShellCommand::ToggleScreenOverlay),
        c(ShellCommand::FindHacks(None)),
        c(ShellCommand::ApplyPatchFile(None)),
        c(ShellCommand::About),
        c(ShellCommand::SetAudience(Audience::Developer)),
    ];
    assert_eq!(palette_actions(&shell, &player), player_list);
    let developer_only = [
        c(ShellCommand::OpenMusic),
        c(ShellCommand::CompareWithGame),
        A::TogglePerformance,
        c(ShellCommand::TogglePerformanceRecording),
        c(ShellCommand::OpenDebugger),
        c(ShellCommand::DebuggerPreset(DebuggerPreset::Debug)),
        c(ShellCommand::DebuggerPreset(DebuggerPreset::Graphics)),
        c(ShellCommand::DebuggerPreset(DebuggerPreset::Audio)),
        c(ShellCommand::OpenEvents),
        c(ShellCommand::OpenVdpViewer(Viewer::Palette)),
        c(ShellCommand::OpenVdpViewer(Viewer::Tiles)),
        c(ShellCommand::OpenVdpViewer(Viewer::Planes)),
        c(ShellCommand::OpenVdpViewer(Viewer::Sprites)),
        c(ShellCommand::OpenVdpViewer(Viewer::Registers)),
        c(ShellCommand::SetIntegrityMode(true)),
        c(ShellCommand::AdvanceFrame),
        c(ShellCommand::Continue),
        c(ShellCommand::StepInstruction),
    ];
    let developer_entries = shell.palette_entries(&developer, false);
    let developer_list: Vec<_> = developer_entries.iter().map(|entry| entry.action).collect();
    for action in &developer_only {
        assert!(!player_list.contains(action), "{action:?}");
        assert!(developer_list.contains(action), "{action:?}");
    }
    // A strict superset: every Player command but the view switch, which
    // turns the other way.
    for action in &player_list {
        let action = match action {
            A::Command(ShellCommand::SetAudience(_)) => {
                c(ShellCommand::SetAudience(Audience::Player))
            }
            other => *other,
        };
        assert!(developer_list.contains(&action), "{action:?}");
    }
    // Nothing else: the Player list, the developer commands, and Debug's
    // Rewind one field beside Game's Rewind.
    assert_eq!(
        developer_list.len(),
        player_list.len() + developer_only.len() + 1
    );
    let rewind = developer_entries
        .iter()
        .filter(|entry| entry.action == c(ShellCommand::RewindField))
        .map(|entry| (entry.section, entry.audience))
        .collect::<Vec<_>>();
    assert_eq!(
        rewind,
        [
            (PaletteSection::Game, Audience::Player),
            (PaletteSection::Debug, Audience::Developer),
        ]
    );
    assert!(
        shell
            .palette_entries(&player, false)
            .iter()
            .all(|entry| entry.audience == Audience::Player
                && entry.section != PaletteSection::Debug)
    );
}

/// Ctrl+K opens the palette over the game; typing filters it, the arrows
/// move over the matches and Enter runs the selected one and closes it.
#[test]
fn the_palette_filters_moves_and_runs_from_the_keyboard() {
    let mut script = UiScript::default();
    let model = ShellModel {
        audience: Audience::Player,
        ..running(&EMPTY)
    };
    script.frame(model, []);
    script.frame(model, palette_events());
    assert!(script.shell.palette_open());
    let opened = script.frame(model, []);
    assert!(
        opened.output.commands.is_empty(),
        "{:?}",
        opened.output.commands
    );
    let (_, dialog) = opened.node(Role::Dialog, "Command palette");
    assert!(dialog.is_modal());
    opened.node(Role::TextInput, "Search commands");
    opened.node(Role::Button, "Save state");
    // The Player view lists no developer command.
    assert!(opened.find(Role::Button, "Open debugger").is_none());
    assert!(opened.find(Role::Button, "Music").is_none());

    // "screen": Screenshot (Game), then Fullscreen (View).
    let filtered = script.frame(model, [UiEvent::Text("screen".into())]);
    assert!(script.shell.palette_open());
    let screenshot = filtered.node(Role::Button, "Screenshot").1;
    assert!(screenshot.is_selected().unwrap_or(false));
    filtered.node(Role::Button, "Fullscreen");
    assert!(filtered.find(Role::Button, "Save state").is_none());
    let moved = script.press(model, Key::ArrowDown);
    assert!(moved.output.commands.is_empty());
    assert!(
        moved
            .node(Role::Button, "Fullscreen")
            .1
            .is_selected()
            .unwrap_or(false)
    );
    let ran = script.press(model, Key::Enter);
    assert_eq!(ran.output.commands, [ShellCommand::ToggleFullscreen]);
    assert!(!script.shell.palette_open());

    // A search that matches nothing says so, and Enter runs nothing.
    script.frame(model, []);
    script.frame(model, palette_events());
    let none = script.frame(model, [UiEvent::Text("debug".into())]);
    none.text("No commands match");
    let enter = script.press(model, Key::Enter);
    assert!(enter.output.commands.is_empty());
    assert!(script.shell.palette_open());
}

/// Escape closes the palette before anything else: it does not open the
/// quick menu (UX-A4) while the palette is open, and does once it is gone.
#[test]
fn escape_closes_the_palette_before_the_quick_menu() {
    let mut script = UiScript::default();
    let model = ShellModel {
        audience: Audience::Player,
        ..running(&EMPTY)
    };
    script.frame(model, []);
    script.frame(model, palette_events());
    assert!(script.shell.palette_open());
    let closed = script.press(model, Key::Escape);
    assert!(
        closed.output.commands.is_empty(),
        "{:?}",
        closed.output.commands
    );
    assert!(!script.shell.palette_open());
    script.frame(model, []);
    let quick = script.press(model, Key::Escape);
    assert_eq!(quick.output.commands, [ShellCommand::OpenQuickMenu]);
}

/// The palette never opens over the quick menu or a host window, and in
/// the Developer view Enter runs a debugger layout preset.
#[test]
fn the_palette_respects_modal_precedence_and_runs_presets() {
    use top_ui::{debugger::DebuggerPreset, shell::QuickMenuModel};
    let mut script = UiScript::default();
    let developer = running(&EMPTY);
    for model in [
        ShellModel {
            quick_menu: Some(QuickMenuModel {
                ready: true,
                save_queued: false,
            }),
            ..developer
        },
        ShellModel {
            host_overlay: true,
            ..developer
        },
    ] {
        script.frame(model, []);
        script.frame(model, palette_events());
        assert!(!script.shell.palette_open());
    }
    script.frame(developer, []);
    script.frame(developer, []);
    script.frame(developer, palette_events());
    assert!(script.shell.palette_open());
    script.frame(developer, []);
    let audio = script.frame(developer, [UiEvent::Text("layout audio".into())]);
    audio.node(Role::Button, "Debugger layout: Audio");
    let ran = script.press(developer, Key::Enter);
    assert_eq!(
        ran.output.commands,
        [ShellCommand::DebuggerPreset(DebuggerPreset::Audio)]
    );
    assert!(!script.shell.palette_open());
}

#[test]
fn tdo_compare_and_game_only_keep_the_native_picture_area() {
    use top_ui::shell::{CompareModel, CompareSide, DiscKind, DiscReading, Screen};

    let mut script = UiScript {
        surface: Some(([1200, 800], 1.)),
        ..UiScript::default()
    };
    let disc = DiscReading {
        kind: DiscKind::Tdo,
        video_fault: false,
        tray: Some((false, 1, 0)),
        titles: vec!["Synthetic Opera Volume".into()],
        short: "3DO".into(),
        detail: "Panasonic FZ-1".into(),
    };
    let mut model = running(&EMPTY);
    model.status.cd = Some(&disc);
    let video = model.game.and_then(|game| game.video);
    script.shell.set_compare(Some(CompareModel {
        sides: [
            CompareSide {
                title: "Synthetic Opera Volume".into(),
                system: "3DO".into(),
                video,
                ..CompareSide::default()
            },
            CompareSide {
                title: "Fixture".into(),
                system: "Mega Drive".into(),
                video,
                ..CompareSide::default()
            },
        ],
        active: Screen::One,
        ..CompareModel::default()
    }));
    let compared = script.frame(model, []);
    let left = compared.output.video_rect.unwrap();
    let right = compared.output.compare_rect.unwrap();
    assert!(left.x + left.width <= right.x);

    script.shell.set_compare(None);
    enter_capture(&mut script, model);
    let capture = script.frame(model, []);
    assert!(capture.output.game_only);
    assert_eq!(
        capture.output.video_rect,
        Some(Rect {
            x: 67,
            y: 0,
            width: 1066,
            height: 800
        })
    );
}

/// Two machines side by side have a status bar each, from their own facts.
/// One machine has the one bar it always had.
#[test]
#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)] // One journey through the bars.
fn each_of_two_machines_has_its_own_status_bar() {
    use egui::PointerButton;
    use top_ui::achievements::{AchievementsState, StatusPill};
    use top_ui::shell::{
        CompareCommand, CompareModel, CompareSide, Screen, ShellStatus, SideStatus,
    };

    const WIDTH: u32 = 1800;
    let reading = |ratio, rewind| ShellStatus {
        speed: Some(SpeedReading {
            ratio,
            band: SpeedBand::Full,
        }),
        rewind_seconds: Some(rewind),
        video_backend: Some("OpenGL"),
        audio: Some(AudioState {
            band: AudioBand::Dynamic,
            muted: false,
        }),
        ..ShellStatus::default()
    };
    let one = SideStatus {
        status: reading(1., 10.),
        ..SideStatus::default()
    };
    let mut two = SideStatus {
        paused: true,
        status: reading(1., 3.5),
        ..SideStatus::default()
    };
    two.status.audio.as_mut().unwrap().band = AudioBand::OtherScreen;
    let sides = [one, two];
    let mut model = running(&EMPTY);
    model.status = one.status;
    model.sides = Some(&sides);
    let mut script = UiScript {
        surface: Some(([WIDTH, 700], 1.)),
        ..UiScript::default()
    };
    // The labels of the bar, from left to right, in each half of the window.
    let chips = |state: &State| {
        let mut found = [Vec::new(), Vec::new()];
        for (_, node) in &state.tree.nodes {
            let label = node.value().or(node.label()).unwrap_or_default();
            let known = ["Speed", "Paused", "Rewind ", "Video ", "Audio ", "Slot "];
            if node.role() == Role::Label && known.iter().any(|start| label.starts_with(start)) {
                let bounds = node.bounds().unwrap();
                let half = usize::from(bounds.x0 > f64::from(WIDTH / 2));
                found[half].push((bounds.x0 as i64, label.to_owned()));
            }
        }
        found.map(|mut side| {
            side.sort();
            side.into_iter().map(|(_, label)| label).collect::<Vec<_>>()
        })
    };

    // The sides alone change nothing for one machine.
    let first = [
        "Speed 100 %",
        "Rewind 10.0 s",
        "Video OpenGL",
        "Audio on",
        "Slot 1",
    ];
    let alone = script.frame(model, []);
    let [bar, rest] = chips(&alone);
    assert_eq!(bar, first);
    assert!(rest.is_empty(), "{rest:?}");
    assert!(alone.find(Role::Group, "Status of screen 1").is_none());

    let video = model.game.unwrap().video;
    let side = |title: &str| CompareSide {
        title: title.into(),
        system: "Mega Drive".into(),
        video,
        ..CompareSide::default()
    };
    script.shell.set_compare(Some(CompareModel {
        sides: [side("Port A"), side("Port B")],
        active: Screen::One,
        ..CompareModel::default()
    }));
    let both = script.frame(model, []);
    let [left, right] = chips(&both);
    assert_eq!(left, first);
    assert_eq!(
        right,
        [
            "Paused",
            "Rewind 3.5 s",
            "Video OpenGL",
            "Audio muted",
            "Slot 1"
        ]
    );
    both.node(Role::Group, "Status of screen 1");
    both.node(Role::Group, "Status of screen 2");
    let (_, muted) = both.node(Role::Label, "Audio muted");
    assert_eq!(
        muted.description(),
        Some("Silent: the other screen has the sound.")
    );
    // Each bar is under its own picture.
    let bounds = muted.bounds().unwrap();
    let picture = both.output.compare_rect.unwrap();
    assert!(bounds.y0 >= f64::from(picture.y + picture.height));
    assert_eq!(picture.width, both.output.video_rect.unwrap().width);

    // The accent line marks the bar of the active screen and no other.
    let marks = |state: &State| {
        let line = &state.pixels[((698 * WIDTH + 4) * 4) as usize..][..4];
        let other = &state.pixels[((698 * WIDTH + WIDTH - 5) * 4) as usize..][..4];
        (line.to_vec(), other.to_vec())
    };
    let (active, passive) = marks(&both);
    assert_ne!(active, passive);
    script.shell.set_compare(Some(CompareModel {
        sides: [side("Port A"), side("Port B")],
        active: Screen::Two,
        ..CompareModel::default()
    }));
    let swapped = script.frame(model, []);
    assert_eq!(marks(&swapped), (passive, active));
    // The bar of the other screen makes it the active one, as its caption does.
    let at = [6., 690.];
    let press = |pressed| UiEvent::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    script.frame(model, [UiEvent::PointerMoved(at)]);
    script.frame(model, [press(true)]);
    let clicked = script.frame(model, [press(false)]);
    assert_eq!(
        clicked.output.commands,
        [ShellCommand::Compare(CompareCommand::Activate(Screen::One))]
    );
    // A chip of that bar keeps its click to itself.
    let pill = StatusPill {
        state: AchievementsState::Hardcore,
        rich_presence: None,
        detail: None,
    };
    let mut sides = sides;
    sides[0].status.achievements = Some(&pill);
    model.sides = Some(&sides);
    let shown = script.frame(model, []);
    let (_, node) = shown.node(Role::Button, "RA: Hardcore");
    let bounds = node.bounds().unwrap();
    let at = [
        f64::midpoint(bounds.x0, bounds.x1) as f32,
        f64::midpoint(bounds.y0, bounds.y1) as f32,
    ];
    let press = |pressed| UiEvent::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    script.frame(model, [UiEvent::PointerMoved(at)]);
    script.frame(model, [press(true)]);
    let clicked = script.frame(model, [press(false)]);
    assert_eq!(clicked.output.commands, [ShellCommand::OpenAchievements]);
}

/// The movie commands of the Tools menu: one that cannot run says why, and a
/// movie that is active leaves only the command that ends it.
#[test]
fn a_movie_command_that_cannot_run_says_why() {
    use top_ui::shell::{MovieMode, MovieOffer, MovieReading};

    const HERE: &str = "Record movie from here";
    const START: &str = "Record movie from power-on";
    let mut model = running(&EMPTY);
    let tools = menu_of(model, "Tools", |_| {});
    for item in [HERE, START, "Play movie…"] {
        assert!(tools.find(Role::MenuItem, item).is_none(), "{item}");
    }

    model.status.record_movie = Some(MovieOffer::Cheats);
    model.status.record_movie_start = Some(MovieOffer::Ready);
    model.status.can_play_movie = true;
    let mut script = UiScript::default();
    let closed = script.frame(model, []);
    script.frame(model, [closed.click("Tools")]);
    let tools = script.frame(model, []);
    let (_, here) = tools.node(Role::MenuItem, HERE);
    assert!(here.is_disabled());
    assert_eq!(
        here.description(),
        Some("Cheats have changed this game. Record from power-on instead.")
    );
    let (_, start) = tools.node(Role::MenuItem, START);
    assert!(!start.is_disabled());
    assert_eq!(
        start.description(),
        Some("The movie file contains no saved state of the game. A recording from here does.")
    );
    tools.node(Role::MenuItem, "Play movie…");
    assert_eq!(
        script.frame(model, [tools.click(START)]).output.commands,
        [ShellCommand::RecordMovieFromStart]
    );

    model.status.record_movie = Some(MovieOffer::Ready);
    let tools = menu_of(model, "Tools", |_| {});
    assert_eq!(
        tools.node(Role::MenuItem, HERE).1.description(),
        Some(
            "The movie file contains a saved state of the game. A recording from power-on does not."
        )
    );

    for (offer, reason) in [
        (MovieOffer::NotHere, "cannot be recorded yet"),
        (MovieOffer::Part("XBAND"), "XBAND"),
        (MovieOffer::LighterExecution, "Accurate"),
        (MovieOffer::OutsideLine, "modem"),
        (MovieOffer::Modified, "debugger"),
        (MovieOffer::NoRestart, "from its file"),
    ] {
        model.status.record_movie = Some(offer);
        let tools = menu_of(model, "Tools", |_| {});
        let (_, here) = tools.node(Role::MenuItem, HERE);
        assert!(here.is_disabled());
        assert!(here.description().unwrap().contains(reason), "{offer:?}");
    }

    model.status.movie = Some(MovieReading {
        mode: MovieMode::Recording,
        turn: 1,
        end: 1,
        rerecords: 0,
        tainted: false,
        unchecked: false,
        diverged: false,
    });
    let tools = menu_of(model, "Tools", |_| {});
    tools.node(Role::MenuItem, "Stop and save movie");
    assert!(tools.find(Role::MenuItem, HERE).is_none());
    assert!(tools.find(Role::MenuItem, START).is_none());
}

#[test]
fn the_notice_of_a_saved_movie_shows_its_folder_and_copies_its_path() {
    let path = "/Movies/Game.topmovie";
    let mut model = running(&EMPTY);
    model.notice = Some(Notice {
        message: "Movie saved",
        reveal_screenshot: true,
        copy_path: Some(path),
        until: 1e9,
    });
    let mut script = UiScript::default();
    script.frame(model, []);
    let shown = script.frame(model, []);
    let revealed = script.frame(model, [shown.click("Show in folder")]);
    assert_eq!(revealed.output.commands, [ShellCommand::RevealScreenshot]);
    let copied = script.frame(model, [shown.click("Copy path")]);
    assert_eq!(copied.clipboard.as_deref(), Some(path));
    assert!(copied.output.commands.is_empty());
    let after = script.frame(model, []);
    after.node(Role::Button, "Copied");
    // Without a file there is nothing to copy.
    model.notice.as_mut().unwrap().copy_path = None;
    let plain = script.frame(model, []);
    assert!(plain.find(Role::Button, "Copy path").is_none());
    assert!(plain.find(Role::Button, "Copied").is_none());
}
