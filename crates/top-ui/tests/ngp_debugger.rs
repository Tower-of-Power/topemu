// SPDX-License-Identifier: MPL-2.0
//! The Pocket debugger workspace (F-NGP-DBG-UI). A synthetic program stops on a
//! breakpoint, and each panel is painted from that session.
//!
//! `TOP_UI_DUMP=<dir>` writes `pocket-debug-*.png` for the panels this test opens.
use egui::{
    Role,
    accesskit::{Action, ActionRequest, TreeId, TreeUpdate},
};
use std::num::NonZeroU64;
use top_core::{
    System,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, Rule,
    RuleSelector, RunControl, RunOutcome, VideoOut,
};
use top_session::{NgpSession, TLCS900H, ngp_symbols::NgpSymbols};
use top_ui::{Painter, UiBridge, UiEvent, UiInput, debugger::Debugger};

const SIZE: [u32; 2] = [1280, 800];
const CALL: u32 = 0x00ff_0005;

struct State {
    tree: TreeUpdate,
    pixels: Vec<u8>,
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
        self.tree.nodes.iter().any(|(_, node)| {
            node.value() == Some(text)
                || node.label() == Some(text)
                || node.value().is_some_and(|value| value.starts_with(text))
                || node.label().is_some_and(|label| label.starts_with(text))
        })
    }

    fn assert_has(&self, text: &str) {
        assert!(self.contains(text), "missing {text:?}: {:#?}", self.texts());
    }

    fn assert_absent(&self, text: &str) {
        assert!(
            !self.contains(text),
            "{text:?} should not be offered: {:#?}",
            self.texts()
        );
    }

    /// Write this frame when `TOP_UI_DUMP` is set. The name is the file stem.
    fn dump(&self, name: &str) {
        assert!(!self.pixels.is_empty(), "{name} was not rasterised");
        let Some(dir) = std::env::var_os("TOP_UI_DUMP") else {
            return;
        };
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create(&path).unwrap()),
            SIZE[0],
            SIZE[1],
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&self.pixels).unwrap();
    }
}

struct Sinks;
impl AudioSink for Sinks {
    fn push(&mut self, _: PcmBatch<'_>) {}
}
impl EffectSink for Sinks {
    fn stage(&mut self, _: Effect) {}
}

fn program() -> System<top_core::ngp::Ngp> {
    let mut bios = vec![0; BIOS_LEN];
    bios[..5].copy_from_slice(&[0x47, 0x00, 0x60, 0x00, 0x00]); // LD XSP,6000h
    bios[5..9].copy_from_slice(&[0x1d, 0x20, 0x00, 0xff]); // CALL ff0020h
    bios[0xff00..0xff04].copy_from_slice(&0x00ff_0000u32.to_le_bytes());
    let mut cart = vec![0; 0x8_0000];
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU DEBUG");
    System::ngp_testboot(Model::Ngpc, bios.into(), cart.into(), NonZeroU64::MIN).unwrap()
}

fn run(session: &mut NgpSession) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: false,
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

#[derive(Default)]
struct Script {
    bridge: UiBridge,
    painter: Painter,
    backend: Reference,
    workspace: Debugger,
    tick: u32,
    ready: bool,
}

impl Script {
    fn frame(
        &mut self,
        session: &mut NgpSession,
        events: impl IntoIterator<Item = UiEvent>,
    ) -> State {
        self.tick += 1;
        let input = UiInput {
            size: SIZE,
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        };
        let probe = session
            .probe()
            .expect("the Pocket session opens its debugger");
        let mut view = self.workspace.view_request().capture(probe);
        self.workspace.accept_tools(&mut view);
        let out = self.bridge.run(input, events, |ui| {
            self.workspace.show(ui, &view);
        });
        if !self.ready {
            self.backend
                .configure_surface(&SurfaceConfig { size: SIZE })
                .unwrap();
            self.ready = true;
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
        State {
            tree: out.accessibility.unwrap(),
            pixels,
        }
    }

    fn open(&mut self, session: &mut NgpSession, from: &State, name: &str) -> State {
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
fn the_pocket_workspace_opens_and_stops_on_a_breakpoint() {
    let mut symbols = NgpSymbols::default();
    symbols
        .add_map("game.map", "tlcs900 FF0005 CallSite\n")
        .unwrap();
    let mut session = NgpSession::from_system(program());
    session.set_symbols(symbols.clone());
    let mut script = Script::default();
    script.workspace.set_ngp_symbols(&symbols);

    let cpu = script.frame(&mut session, []);
    cpu.dump("pocket-debug-cpu");
    for tab in [
        "CPU",
        "Edit & freeze",
        "Search",
        "Trace",
        "Code / data",
        "Profiler",
        "Hardware",
        "BIOS calls",
    ] {
        cpu.assert_has(tab);
    }
    cpu.assert_has("Each repeat");
    cpu.assert_has("GEAR");
    cpu.assert_absent("Step field");

    let edits = script.open(&mut session, &cpu, "Edit & freeze");
    edits.dump("pocket-debug-edits");
    edits.assert_has("Edit & freeze");

    let search = script.open(&mut session, &edits, "Search");
    search.dump("pocket-debug-search");

    let trace = script.open(&mut session, &search, "Trace");
    trace.dump("pocket-debug-trace");
    trace.assert_has("Start trace");

    let cdl = script.open(&mut session, &trace, "Code / data");
    cdl.dump("pocket-debug-cdl");

    let profile = script.open(&mut session, &cdl, "Profiler");
    profile.dump("pocket-debug-profile");
    profile.assert_has("Start capture");

    let hardware = script.open(&mut session, &profile, "Hardware");
    let raster = script.open(&mut session, &hardware, "Raster");
    raster.dump("pocket-debug-raster");
    raster.assert_has("Raster");
    raster.assert_has("This line only. Earlier lines are not kept.");

    let graphics = script.open(&mut session, &raster, "Graphics");
    graphics.dump("pocket-debug-graphics");
    graphics.assert_has("K2GE graphics");

    let peripherals = script.open(&mut session, &graphics, "Peripherals");
    peripherals.dump("pocket-debug-peripherals");
    peripherals.assert_has("Gear 4 ÷16");

    let sound = script.open(&mut session, &peripherals, "Sound");
    sound.dump("pocket-debug-sound");
    sound.assert_has("T6W28");

    let flash = script.open(&mut session, &sound, "Flash");
    flash.dump("pocket-debug-flash");
    flash.assert_has("Cartridge flash");

    let bios = script.open(&mut session, &flash, "BIOS calls");
    bios.dump("pocket-debug-bios");
    bios.assert_has("Start capture");

    session
        .probe()
        .unwrap()
        .set_rule(Rule {
            source: TLCS900H,
            selector: RuleSelector::Instruction { pc: CALL },
        })
        .unwrap();
    let outcome = run(&mut session);
    let RunOutcome::Stopped(stop) = &outcome else {
        panic!("the call was not reached: {outcome:?}");
    };
    assert_eq!(stop.stops.len(), 1);
    {
        let probe = session.probe().unwrap();
        script.workspace.observe(probe, &outcome);
    }
    let stopped = script.frame(&mut session, []);
    let at_call = script.open(&mut session, &stopped, "CPU");
    at_call.dump("pocket-debug-breakpoint");
    at_call.assert_has("TLCS-900/H $FF0005  CallSite");
}
