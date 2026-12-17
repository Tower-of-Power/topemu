// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 chip inspectors in the debugger workspace (M-A26 DBG-2).
//! A scripted program writes known TIA, audio and RIOT registers and stops on
//! a rule. Each tab is painted from the captured view and compared with the
//! values the program wrote.
//!
//! `TOP_UI_DUMP=<dir>` writes each painted frame as `<test>-<tick>.rgba`, raw
//! RGBA at 1280x800, for a person who wants to look at the gallery.
#![allow(clippy::cast_precision_loss)] // A pitch in millihertz is far below 2^52.
use egui::{
    Role,
    accesskit::{Action, ActionRequest, TreeId, TreeUpdate},
};
use std::num::NonZeroU64;
use top_core::a2600::Config;
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, Probe,
    Rule, RuleSelector, RunControl, RunOutcome, SourceId, VideoOut,
};
use top_session::{A2600Session, A2600Settings, Crop, Layout};
use top_ui::{Painter, UiBridge, UiEvent, UiInput, debugger::Debugger};

const SIZE: [u32; 2] = [1280, 800];
const CPU: SourceId = SourceId(1);

/// The values the program leaves in the chips.
const SCRIPT: &[(u8, u8)] = &[
    (0x04, 0x13), // NUSIZ0: missile width 2, three close copies
    (0x05, 0x25), // NUSIZ1: missile width 4, double size
    (0x06, 0x4e), // COLUP0
    (0x07, 0x9a), // COLUP1
    (0x08, 0x1c), // COLUPF
    (0x09, 0x02), // COLUBK
    (0x0a, 0x35), // CTRLPF: reflect, priority, ball width 8
    (0x0b, 0x08), // REFP0
    (0x0d, 0xa0), // PF0
    (0x0e, 0x55), // PF1
    (0x0f, 0xaa), // PF2
    (0x1b, 0x3c), // GRP0
    (0x1c, 0xc3), // GRP1
    (0x1b, 0x18), // GRP0 again, so P0 keeps $3C as its delayed copy
    (0x25, 0x01), // VDELP0
    (0x1d, 0x02), // ENAM0
    (0x28, 0x02), // RESMP0
    (0x20, 0x70), // HMP0
    (0x21, 0x90), // HMP1
    (0x15, 0x04), // AUDC0: divide by two
    (0x16, 0x0c), // AUDC1: divide by six
    (0x17, 0x0f), // AUDF0
    (0x18, 0x00), // AUDF1
    (0x19, 0x0a), // AUDV0
    (0x1a, 0x05), // AUDV1
];

/// Write `SCRIPT`, then the RIOT's ports and timer, idle a few cycles and
/// jam. Returns the image and the address of the instruction to stop on.
fn program() -> (Box<[u8]>, u32) {
    let mut code = vec![0x78, 0xd8, 0xa2, 0xff, 0x9a]; // SEI CLD LDX #$FF TXS
    for &(register, value) in SCRIPT {
        code.extend_from_slice(&[0xa9, value, 0x85, register]); // LDA #value, STA register
    }
    for (address, value) in [(0x0281_u16, 0x0f_u8), (0x0280, 0xa5), (0x0296, 0x20)] {
        let [low, high] = address.to_le_bytes();
        code.extend_from_slice(&[0xa9, value, 0x8d, low, high]); // SWACNT, SWCHA, TIM64T
    }
    code.extend_from_slice(&[0xea; 4]);
    let end = 0xf000 + u32::try_from(code.len()).unwrap();
    code.push(0x02);
    let mut image = vec![0xea; 4096];
    image[..code.len()].copy_from_slice(&code);
    image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    (image.into(), end)
}

struct Sinks;
impl AudioSink for Sinks {
    fn push(&mut self, _: PcmBatch<'_>) {}
}
impl EffectSink for Sinks {
    fn stage(&mut self, _: Effect) {}
}

fn run(session: &mut dyn CoreSession) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: true,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Sinks,
            effects: &mut Sinks,
        },
    )
}

fn stopped() -> A2600Session {
    let (image, end) = program();
    let settings = A2600Settings {
        crop: Crop::Layout(Layout::Hz60),
        ..A2600Settings::new(Config::default())
    };
    let mut session = A2600Session::new(settings, image, None, NonZeroU64::MIN).unwrap();
    session
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Instruction { pc: end },
        })
        .unwrap();
    for _ in 0..4 {
        if let RunOutcome::Stopped(stop) = run(&mut session) {
            assert_eq!(stop.stops.len(), 1);
            return session;
        }
    }
    panic!("the program did not reach its stop");
}

struct State {
    tree: TreeUpdate,
}
impl State {
    fn texts(&self) -> Vec<(Role, Option<&str>, Option<&str>)> {
        self.tree
            .nodes
            .iter()
            .map(|(_, node)| (node.role(), node.label(), node.value()))
            .collect()
    }
    fn contains(&self, text: &str) -> bool {
        self.tree
            .nodes
            .iter()
            .any(|(_, node)| node.value() == Some(text) || node.label() == Some(text))
    }
    fn starts(&self, prefix: &str) -> bool {
        self.tree.nodes.iter().any(|(_, node)| {
            node.value().is_some_and(|value| value.starts_with(prefix))
                || node.label().is_some_and(|label| label.starts_with(prefix))
        })
    }
    fn assert_has(&self, text: &str) {
        assert!(self.contains(text), "missing {text:?}: {:#?}", self.texts());
    }
}

#[derive(Default)]
struct Script {
    bridge: UiBridge,
    painter: Painter,
    backend: Reference,
    workspace: Debugger,
    tick: u32,
}

impl Script {
    fn frame(
        &mut self,
        session: &mut A2600Session,
        events: impl IntoIterator<Item = UiEvent>,
    ) -> State {
        self.tick += 1;
        let input = UiInput {
            size: SIZE,
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        };
        let probe = session.probe().unwrap();
        let mut view = self.workspace.view_request().capture(probe);
        self.workspace.accept_tools(&mut view);
        let mut out = self.bridge.run(input, events, |ui| {
            self.workspace.show(ui, &view);
        });
        if let Ok(dir) = std::env::var("TOP_UI_DUMP") {
            if self.tick == 1 {
                self.backend
                    .configure_surface(&SurfaceConfig { size: SIZE })
                    .unwrap();
            }
            let mut frame = self.backend.begin_frame().unwrap();
            self.painter
                .paint(
                    &mut self.backend,
                    &mut frame,
                    out.pixels_per_point,
                    out.textures,
                    &out.meshes,
                    |message| panic!("{message}"),
                )
                .unwrap();
            self.backend
                .end_frame(frame, PresentRequest { vsync: Vsync::Off })
                .unwrap();
            let mut pixels = vec![0; SIZE[0] as usize * SIZE[1] as usize * 4];
            self.backend
                .read_back(ReadTarget::Composed, &mut pixels)
                .unwrap();
            let test = std::thread::current().name().unwrap_or("frame").to_owned();
            std::fs::write(format!("{dir}/{test}-{:02}.rgba", self.tick), &pixels).unwrap();
        } else {
            // Nothing paints, so the frame's texture changes are not applied.
            out.textures.clear();
        }
        State {
            tree: out.accessibility.unwrap(),
        }
    }

    /// Click the tab called `name`, then paint the panel it opens.
    fn open(&mut self, session: &mut A2600Session, from: &State, name: &str) -> State {
        let (id, _) = from
            .tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(name) && node.supports_action(Action::Click))
            .unwrap_or_else(|| panic!("missing tab {name}: {:#?}", from.texts()));
        self.frame(
            session,
            [UiEvent::Accessibility(ActionRequest {
                action: Action::Click,
                target_node: *id,
                target_tree: TreeId::ROOT,
                data: None,
            })],
        );
        self.frame(session, [])
    }
}

#[test]
fn the_chip_tabs_show_what_the_program_wrote() {
    let mut session = stopped();
    let mut script = Script::default();
    let cpu = script.frame(&mut session, []);
    for tab in ["CPU", "TIA objects", "Collisions", "TIA sound", "RIOT"] {
        cpu.assert_has(tab);
    }

    let objects = script.open(&mut session, &cpu, "TIA objects");
    for text in [
        "Three copies, close",
        "One copy, double size",
        "$13",
        "$25",
        "%00011000",
        "%00111100",
        "%11000011",
        "$7 (+7)",
        "$9 (-7)",
        "Locked to P0",
    ] {
        objects.assert_has(text);
    }
    assert!(objects.starts("PF0 %10100000  PF1 %01010101  PF2 %10101010"));
    assert!(objects.starts("CTRLPF $35 · reflect On · score Off · priority On"));
    assert!(objects.starts("COLUP0 $4E  COLUP1 $9A  COLUPF $1C  COLUBK $02"));

    let collisions = script.open(&mut session, &objects, "Collisions");
    collisions.assert_has("Collision latches");
    collisions.assert_has("CXBLPF $00");

    let sound = script.open(&mut session, &collisions, "TIA sound");
    for text in [
        "$4",
        "$0F",
        "$A",
        "$C",
        "$00",
        "$5",
        "Tone, 2 shifts per cycle",
    ] {
        sound.assert_has(text);
    }
    sound.assert_has("Tone, 6 shifts per cycle");
    // The pitch of channel 0 is the shift rate divided by 16 counts of 2.
    let shift = session.a2600_view().unwrap().sound.shift_millihertz;
    let hertz = (shift / 32) as f64 / 1000.;
    assert!(sound.starts(&format!("{hertz:.1} Hz · ")));

    let riot = script.open(&mut session, &sound, "RIOT");
    for text in ["Interval timer", "SWCHA", "SWCHB", "%10100101", "%00001111"] {
        riot.assert_has(text);
    }
    assert!(riot.starts("INTIM $"));
    assert!(riot.starts("Timer flag Off · edge flag Off"));
    riot.assert_has("Game reset");
    riot.assert_has("Released");
    assert_eq!(
        session.rules().len(),
        1,
        "looking at the chips adds no rule"
    );
}
