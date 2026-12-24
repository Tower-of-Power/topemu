// SPDX-License-Identifier: MPL-2.0
//! The debugger workspace against a second session that runs beside it.
//! Every panel is compared with that session's own answers, formatted
//! here and not by the code under test.
//!
//! `TOP_UI_DUMP=<dir>` writes each painted frame there as raw RGBA, for a
//! person who wants to look at what a golden hash stands for.
use egui::{
    Role,
    accesskit::{Action, ActionRequest, Live, Node, NodeId, Toggled, TreeId, TreeUpdate},
};
use sha2::{Digest, Sha256};
#[path = "../../top-core/tests/support/mod.rs"]
mod fixture;
use std::collections::HashMap;
use top_core::Board;
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_host_api::{
    AudioSink, CoreSession, DebugCpu, Effect, EffectSink, ExecutionPhase, FrameOutputs,
    ListingLine, Location, PcmBatch, Probe, Rule, RuleSelector, RunControl, RunOutcome, StepUnit,
    StopReason, VideoOut,
};
use top_session::{DebugSession, M68K, Z80};
use top_test_pattern::TestPatternSession;
use top_ui::{
    Key, Modifiers, Painter, UiBridge, UiEvent, UiInput,
    debugger::{CHANGED, Command, Debugger, NEXT},
};

const SIZE: [u32; 2] = [1280, 800];

struct State {
    tree: TreeUpdate,
    hash: String,
    clipboard: Option<String>,
}
impl State {
    fn find(&self, role: Role, name: &str) -> Option<(NodeId, &Node)> {
        self.tree
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == role
                    && (n.label() == Some(name)
                        || self.tree.nodes.iter().any(|(id, label)| {
                            n.labelled_by().contains(id)
                                && (label.value() == Some(name) || label.label() == Some(name))
                        }))
            })
            .map(|(id, node)| (*id, node))
    }
    fn node(&self, role: Role, name: &str) -> (NodeId, &Node) {
        self.find(role, name)
            .unwrap_or_else(|| panic!("missing {role:?} {name:?}: {:#?}", self.texts()))
    }
    fn action(&self, role: Role, name: &str, action: Action) -> UiEvent {
        let (id, node) = self.node(role, name);
        assert!(node.supports_action(action));
        UiEvent::Accessibility(ActionRequest {
            action,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }
    /// A line of text, as a screen reader gets it.
    fn text(&self, s: &str) -> &Node {
        self.tree
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == Role::Label && n.value() == Some(s))
            .unwrap_or_else(|| panic!("missing {s:?}: {:#?}", self.texts()))
    }
    fn memory_row(&self, prefix: &str) -> &Node {
        self.tree
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.role() == Role::Label && node.value().is_some_and(|v| v.starts_with(prefix))
            })
            .unwrap_or_else(|| panic!("missing row {prefix:?}: {:#?}", self.texts()))
    }
    fn contains(&self, s: &str) -> bool {
        self.tree
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some(s) || n.label() == Some(s))
    }
    fn texts(&self) -> Vec<(Role, Option<&str>, Option<&str>)> {
        self.tree
            .nodes
            .iter()
            .map(|(_, n)| (n.role(), n.label(), n.value()))
            .collect()
    }
}
#[derive(Default)]
struct UiScript {
    bridge: UiBridge,
    painter: Painter,
    backend: Reference,
    workspace: Debugger,
    tick: u32,
    commands: Vec<Command>,
    capture_view: bool,
}
impl UiScript {
    fn frame(
        &mut self,
        session: &mut dyn CoreSession,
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
        let mut cmd = None;
        let mut captured = self
            .capture_view
            .then(|| self.workspace.view_request().capture(probe));
        if let Some(view) = captured.as_mut() {
            self.workspace.accept_tools(view);
        }
        let displayed: &dyn Probe = captured.as_ref().map_or(&*probe, |view| view);
        let out = self.bridge.run(input, events, |ui| {
            if let Some(action) = self.workspace.show(ui, displayed) {
                assert!(cmd.replace(action).is_none());
            }
            if let Some(action) = captured
                .as_ref()
                .and_then(|view| self.workspace.show_console(ui, view))
            {
                assert!(cmd.replace(action).is_none());
            }
        });
        if let Some(cmd) = cmd {
            self.workspace.dispatch(probe, &cmd).unwrap();
            self.commands.push(cmd);
        }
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
                |msg| panic!("{msg}"),
            )
            .unwrap();
        self.backend
            .end_frame(frame, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut pixels = vec![0; SIZE[0] as usize * SIZE[1] as usize * 4];
        self.backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        if let Ok(dir) = std::env::var("TOP_UI_DUMP") {
            let test = std::thread::current().name().unwrap_or("frame").to_owned();
            std::fs::write(format!("{dir}/{test}-{:02}.rgba", self.tick), &pixels).unwrap();
        }
        State {
            tree: out.accessibility.unwrap(),
            hash: format!("{:x}", Sha256::digest(pixels)),
            clipboard: out.clipboard,
        }
    }
    fn key(&mut self, session: &mut dyn CoreSession, key: Key) -> State {
        self.frame(
            session,
            [true, false].map(|pressed| UiEvent::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }),
        )
    }

    fn memory_frame(&mut self, session: &mut dyn CoreSession, events: Vec<UiEvent>) -> State {
        self.tick += 1;
        let view = self
            .workspace
            .memory_view_request()
            .capture(session.probe().unwrap());
        let input = UiInput {
            size: SIZE,
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        };
        let mut out = self.bridge.run(input, events, |ui| {
            self.workspace.show_memory_windows(ui, &view);
        });
        out.textures.clear();
        State {
            tree: out.accessibility.unwrap(),
            hash: String::new(),
            clipboard: None,
        }
    }

    fn memory_click(
        &mut self,
        session: &mut dyn CoreSession,
        state: &State,
        role: Role,
        name: &str,
    ) -> State {
        self.memory_frame(session, vec![state.action(role, name, Action::Click)]);
        self.memory_frame(session, vec![])
    }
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
fn until_stop(session: &mut dyn CoreSession) -> StopReason {
    for _ in 0..8 {
        if let RunOutcome::Stopped(stop) = run(session) {
            return stop;
        }
    }
    panic!("no stop in eight fields");
}
/// main: MOVEQ #1,D0 / ADDQ.W #1,D0 / MOVE.W D0,$FF0000 / BRA.S main
fn native() -> DebugSession {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x7001, 0x5240, 0x33c0, 0x00ff, 0x0000, 0x60f4]);
    let mut s = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    s.symbols().add_map("script.sym", "m68k 100 main").unwrap();
    s
}
/// The Z80 runs mix: INC A / JR mix. The 68000 ends in MULU D0,D1 / BRA.S,
/// and MULU spends most of its time in idle clocks after its last bus cycle.
fn both_cpus() -> DebugSession {
    let mut rom = fixture::header();
    fixture::sound_boot(&mut rom, &[0x3c, 0x18, 0xfd]);
    fixture::emit(&mut rom, &[0xc2c0, 0x60fc]);
    let mut session = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let map = "m68k 100 boot\nz80 0 mix";
    session.symbols().add_map("both.sym", map).unwrap();
    session
}

fn hex(bytes: &[u8]) -> String {
    let bytes: Vec<_> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    bytes.join(" ")
}
fn label(l: Option<&(String, u32)>) -> String {
    match l {
        Some((name, 0)) => name.clone(),
        Some((name, off)) => format!("{name}+${off:X}"),
        None => String::new(),
    }
}
fn place(cpu: &DebugCpu, l: &Location) -> String {
    let mut s = format!("{} ${:0w$X}", cpu.name, l.pc, w = cpu.address_digits);
    for part in [label(l.label.as_ref()), hex(&l.bytes)] {
        if !part.is_empty() {
            s += "  ";
            s += &part;
        }
    }
    s
}
fn listing_name(cpu: &DebugCpu, row: &ListingLine) -> String {
    let mut s = format!("{:0w$X}", row.pc, w = cpu.address_digits);
    for part in [label(row.label.as_ref()), hex(&row.bytes), row.text.clone()] {
        if !part.is_empty() {
            s += "  ";
            s += &part;
        }
    }
    if row.target.is_some() {
        s = format!("{s} <{}>", label(row.target.as_ref()));
    }
    s
}
fn when(p: &dyn Probe, edge: u64) -> String {
    let text = match p.field().map(|f| f.info) {
        Some(f) if f.complete && f.end.edge <= edge => {
            format!("field {} +{}", f.index + 1, edge - f.end.edge)
        }
        Some(f) => format!("field {} +{}", f.index, edge - f.start.edge),
        None => format!("tick {edge}"),
    };
    format!("{text:<18}")
}
/// The raster line a stop's log line shows after its time.
fn raster(p: &dyn Probe) -> String {
    let line = p
        .md_ext()
        .and_then(top_host_api::MdProbeExt::md_raster_line);
    line.map_or_else(String::new, |line| format!("  line {line:<3}"))
}
/// The end of a stop's log line. The scripts here take no exception.
fn activity(stop: &StopReason) -> String {
    use std::fmt::Write as _;
    use top_host_api::CycleKind;
    let seen = stop.stops[0].activity.as_ref();
    let mut text = String::new();
    if let Some(access) = seen.and_then(|seen| seen.access) {
        let verb = match access.kind {
            CycleKind::Read => "read",
            CycleKind::Write => "write",
            CycleKind::Fetch => "",
            other => panic!("no script makes a {other:?} cycle"),
        };
        if !verb.is_empty() {
            let pending = if access.pending { " pending" } else { "" };
            text = format!("  {verb} ${:X}{pending}", access.address);
        }
    }
    for change in seen.iter().flat_map(|seen| &seen.address_registers) {
        let (name, before, after) = (change.name, change.before, change.after);
        let _ = write!(text, "  {name} ${before:X} to ${after:X}");
    }
    text
}
type Registers = HashMap<&'static str, u64>;
fn registers(p: &dyn Probe, cpu: &DebugCpu) -> Registers {
    let all = p.registers(cpu.source).unwrap();
    all.into_iter().map(|r| (r.name, r.value)).collect()
}
fn in_space(cpu: &DebugCpu, address: u64) -> bool {
    address >> (4 * cpu.address_digits) == 0
}

/// The panels of the selected CPU against the oracle's answers at this cut.
/// `before` holds the oracle's registers at the stop the machine last left.
fn check_panels(state: &State, p: &dyn Probe, cpu: &DebugCpu, before: &Registers) {
    for reg in p.registers(cpu.source).unwrap() {
        let width = usize::from(reg.bits).div_ceil(4);
        let cell = state.text(&format!("{:<4} {:0width$X}", reg.name, reg.value));
        let changed = before.get(reg.name).is_some_and(|old| *old != reg.value);
        assert_eq!(
            cell.description(),
            changed.then_some(CHANGED),
            "{}",
            reg.name
        );
        let flags = p.register_flags(cpu.source, reg.name);
        if !flags.is_empty() {
            let mut line = format!("{}:", reg.name);
            for flag in flags.iter().filter(|f| reg.value & (1 << f.bit) != 0) {
                line = format!("{line} {}", flag.name);
            }
            if line.ends_with(':') {
                line += " no flags set";
            }
            state.text(&line);
        }
    }
    match p.location(cpu.source) {
        Ok(live) => {
            state.text(&place(cpu, &live));
            let rules = p.rules();
            let rows = p.listing(cpu.source, live.pc, 12).unwrap();
            for (i, row) in rows.iter().enumerate() {
                let (_, node) = state.node(Role::Button, &listing_name(cpu, row));
                let armed = rules.iter().any(|(_, r)| {
                    *r == Rule {
                        source: cpu.source,
                        selector: RuleSelector::Instruction { pc: row.pc },
                    }
                });
                let (expected, action) = if armed {
                    (Toggled::True, "Remove the breakpoint")
                } else {
                    (Toggled::False, "Break here")
                };
                assert_eq!(node.toggled(), Some(expected));
                let said = if i == 0 {
                    format!("{NEXT}. {action}")
                } else {
                    action.into()
                };
                assert_eq!(node.description(), Some(said.as_str()));
                assert!(node.supports_action(Action::Click));
            }
        }
        Err(_) => assert!(state.contains("No instruction address yet.")),
    }
    for row in 0..8 {
        let start = u64::from(cpu.ram_start) + row * 16;
        let mut line = format!("{start:0w$X} ", w = cpu.address_digits);
        let mut ascii = String::new();
        for address in start..start + 16 {
            let mut byte = [0];
            if in_space(cpu, address) && p.peek(cpu.space, address, &mut byte).is_ok() {
                line = format!("{line} {:02X}", byte[0]);
                let printable = byte[0].is_ascii_graphic() || byte[0] == b' ';
                ascii.push(if printable { byte[0].into() } else { '.' });
            } else {
                line += " --";
                ascii.push(' ');
            }
        }
        if in_space(cpu, start) {
            state.text(&format!("{line}  {ascii}"));
        }
    }
    let partial = p.field().is_some_and(|f| !f.info.complete);
    assert_eq!(state.contains("Partial frame"), partial);
    assert_eq!(state.contains("DBG"), p.armed());
    for (id, rule) in p.rules() {
        if let RuleSelector::Instruction { pc } = rule.selector {
            let name = p.sources().iter().find(|s| s.0 == rule.source).unwrap().1;
            let digits = p.cpus().iter().find(|c| c.source == rule.source).unwrap();
            let rows = p.listing(rule.source, pc, 1).unwrap_or_default();
            let mut what = format!("{name} ${pc:0w$X}", w = digits.address_digits);
            if let Some(l) = rows.first().and_then(|row| row.label.as_ref()) {
                what = format!("{what}  {}", label(Some(l)));
            }
            state.text(&format!("#{id:<3} {what}"));
            state.node(Role::Button, &format!("Remove #{id}  {what}"));
        }
    }
}
/// The newest line of the stop log: when, which rule, why and where.
fn check_log(state: &State, p: &dyn Probe, stop: &StopReason, why: &str) {
    let hit = &stop.stops[0];
    let cpu = p.cpus().iter().find(|c| c.source == hit.source).unwrap();
    let location = hit.location.as_ref().unwrap();
    assert!(location.label.is_some() && !location.bytes.is_empty());
    state.text(&format!(
        "{}{}  #{:<3} {why:<13}  {}{}",
        when(p, hit.at.edge),
        raster(p),
        hit.rule_id,
        place(cpu, location),
        activity(stop)
    ));
    let partial = p.field().is_some_and(|f| !f.info.complete);
    assert_eq!(partial, p.field().is_some() && !stop.field_finalized);
}
fn golden(state: &State, hash: &str) {
    if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        assert_eq!(state.hash, hash);
    }
}

fn check_controls(state: &State) {
    assert!(!state.contains("DBG"));
    for (name, key) in [("Continue", "F5"), ("Step", "F10")] {
        let (_, button) = state.node(Role::Button, name);
        assert_eq!(button.keyboard_shortcut(), Some(key));
    }
    // Each panel has a title to jump to, and each field a name of its own.
    for title in ["CPU", "Memory", "Listing", "Breakpoints", "Stop log"] {
        let mut nodes = state.tree.nodes.iter();
        assert!(nodes.any(|(_, n)| n.role() == Role::Heading && n.value() == Some(title)));
    }
    state.node(Role::TextInput, "Memory address");
}

fn journey(mut actual: impl CoreSession, mut oracle: impl CoreSession, name: &str, hash: &str) {
    let mut script = UiScript::default();
    let cpu = oracle.probe().unwrap().cpus()[0];
    let unit = StepUnit::Instruction { master: cpu.source };
    let mut state = script.frame(&mut actual, []);
    check_controls(&state);
    // A refusal is a sentence, announced where the focus is.
    script.frame(
        &mut actual,
        [state.action(Role::TextInput, "Break at", Action::Focus)],
    );
    script.frame(&mut actual, [UiEvent::Text("$12G".into())]);
    script.key(&mut actual, Key::Enter);
    state = script.frame(&mut actual, []);
    let refusal = state.text("\"$12G\" is not a hexadecimal address.");
    assert_eq!(refusal.live(), Some(Live::Polite));
    assert!(script.commands.is_empty() && actual.probe().unwrap().rules().is_empty());
    for _ in 0..4 {
        script.key(&mut actual, Key::Backspace);
    }
    state = script.frame(&mut actual, []);
    let group = state.node(Role::RadioGroup, "CPU").1;
    assert!(
        group
            .children()
            .contains(&state.node(Role::RadioButton, cpu.name).0)
    );
    let selected = state.node(Role::RadioButton, cpu.name).1.toggled();
    assert_eq!(selected, Some(Toggled::True));
    // The whole journey is keyboard and screen reader: type the label, Enter.
    script.frame(
        &mut actual,
        [state.action(Role::TextInput, "Break at", Action::Focus)],
    );
    script.frame(&mut actual, [UiEvent::Text(name.into())]);
    script.key(&mut actual, Key::Enter);
    let id = oracle.probe().unwrap().break_at_label(name).unwrap();
    assert_eq!(
        actual.probe().unwrap().rules(),
        oracle.probe().unwrap().rules()
    );
    state = script.frame(&mut actual, []);
    // An admitted entry clears, and keeps the keyboard for the next one.
    let (field, node) = state.node(Role::TextInput, "Break at");
    assert_eq!((state.tree.focus, node.value()), (field, Some("")));
    for key in [Key::F5, Key::F10] {
        script.key(&mut actual, key);
        assert_eq!(script.commands, [Command::BreakAtLabel(name.into())]);
    }
    script.frame(
        &mut actual,
        [state.action(Role::Button, "Continue", Action::Focus)],
    );
    for leg in 0..4 {
        let before = registers(oracle.probe().unwrap(), &cpu);
        match leg {
            // Continue by its key and by its button.
            0 => drop(script.key(&mut actual, Key::F5)),
            3 => drop(script.frame(
                &mut actual,
                [state.action(Role::Button, "Continue", Action::Click)],
            )),
            // A stop returns the focus to Step, so Enter steps. So does F10.
            _ => {
                assert_eq!(state.tree.focus, state.node(Role::Button, "Step").0);
                script.key(&mut actual, if leg == 1 { Key::Enter } else { Key::F10 });
                oracle.probe().unwrap().step(unit).unwrap();
            }
        }
        assert!(script.workspace.running());
        let mut stopped = false;
        for _ in 0..8 {
            let expected = run(&mut oracle);
            let answer = run(&mut actual);
            assert_eq!(answer, expected);
            script.workspace.observe(actual.probe().unwrap(), &answer);
            if let RunOutcome::Stopped(stop) = expected {
                state = script.frame(&mut actual, []);
                let breakpoint = leg == 0 || leg == 3;
                assert_eq!(state.tree.focus, state.node(Role::Button, "Step").0);
                let p = oracle.probe().unwrap();
                check_panels(&state, p, &cpu, &before);
                let why = if breakpoint { "Breakpoint" } else { "Step" };
                check_log(&state, p, &stop, why);
                assert_eq!(stop.stops[0].rule_id == id, breakpoint);
                if leg == 2 {
                    golden(&state, hash);
                }
                stopped = true;
                break;
            }
        }
        assert!(stopped && !script.workspace.running());
    }
    assert_eq!(
        script.commands,
        [
            Command::BreakAtLabel(name.into()),
            Command::Continue,
            Command::Step(unit),
            Command::Step(unit),
            Command::Continue
        ]
    );
}
#[test]
fn pattern_script() {
    journey(
        TestPatternSession::new(),
        TestPatternSession::new(),
        "pattern",
        "7e63491d7080977de8a2a9ceeb5c7fcc94134afd8c23b2d511530b9583912688",
    );
}
#[test]
fn native_script() {
    journey(
        native(),
        native(),
        "main",
        "6b9f240d02087732af11c73f2736e23cbe235380c880a36ac5ce427bc4081e1c",
    );
}

fn run_to_stop(script: &mut UiScript, actual: &mut DebugSession) -> RunOutcome {
    for _ in 0..8 {
        let answer = run(actual);
        script.workspace.observe(actual.probe().unwrap(), &answer);
        if matches!(answer, RunOutcome::Stopped(_)) {
            return answer;
        }
    }
    panic!("no stop in eight fields");
}
/// One session for the script and one beside it, both stopped at `label`.
fn stopped_at(label: &str, make: fn() -> DebugSession) -> (UiScript, DebugSession, DebugSession) {
    let (mut actual, mut oracle) = (make(), make());
    let mut script = UiScript::default();
    for session in [&mut actual, &mut oracle] {
        session.break_at_label(label).unwrap();
    }
    let stop = until_stop(&mut oracle);
    let answer = run_to_stop(&mut script, &mut actual);
    assert_eq!(RunOutcome::Stopped(stop), answer);
    (script, actual, oracle)
}
/// Arm the oracle's step, press the workspace's key, and run both to the stop.
fn step_both(
    script: &mut UiScript,
    actual: &mut DebugSession,
    oracle: &mut DebugSession,
    master: top_host_api::SourceId,
) -> StopReason {
    script.key(actual, Key::F10);
    oracle.step(StepUnit::Instruction { master }).unwrap();
    let stop = until_stop(oracle);
    let answer = run_to_stop(script, actual);
    assert_eq!(RunOutcome::Stopped(stop.clone()), answer);
    stop
}

#[test]
fn changes_since_the_last_stop_are_marked() {
    let (mut script, mut actual, mut oracle) = stopped_at("main", native);
    let cpu = oracle.cpus()[0];
    let mut state = script.frame(&mut actual, []);
    // Nothing is marked at the first stop the workspace sees: it has no
    // earlier answer to compare with, and it does not invent one.
    let marked = |state: &State| {
        let mut nodes = state.tree.nodes.iter();
        nodes.any(|(_, n)| n.description().is_some_and(|d| d.starts_with(CHANGED)))
    };
    assert!(!marked(&state));
    // MOVEQ, ADDQ, then the MOVE.W that writes D0 to work RAM.
    for step in 0..3 {
        let before = registers(&oracle, &cpu);
        step_both(&mut script, &mut actual, &mut oracle, M68K);
        state = script.frame(&mut actual, []);
        check_panels(&state, &oracle, &cpu, &before);
        let d0 = state.text(&format!("D0   {:08X}", step.min(1) + 1));
        assert_eq!(d0.description(), (step < 2).then_some(CHANGED));
        let ram = state.text(&format!(
            "FF0000  00 {:02X}{}  {}",
            if step == 2 { 2 } else { 0 },
            " 00".repeat(14),
            ".".repeat(16)
        ));
        let written = format!("{CHANGED}: FF0001");
        assert_eq!(ram.description(), (step == 2).then_some(written.as_str()));
    }
    golden(
        &state,
        "6bf2cb880af42e77c95eefb2b60cf5f61d80f8d3ff1583b18586ace6a06efb74",
    );
    // A row of the listing is a breakpoint toggle. After the BRA.S the
    // listing starts at main again, and its second row is the ADDQ.
    let before = registers(&oracle, &cpu);
    step_both(&mut script, &mut actual, &mut oracle, M68K);
    state = script.frame(&mut actual, []);
    let pc = oracle.location(M68K).unwrap().pc;
    let rows = oracle.listing(M68K, pc, 12).unwrap();
    let row = listing_name(&cpu, &rows[1]);
    script.frame(
        &mut actual,
        [state.action(Role::Button, &row, Action::Click)],
    );
    let rule = Rule {
        source: M68K,
        selector: RuleSelector::Instruction { pc: rows[1].pc },
    };
    let id = oracle.set_rule(rule.clone()).unwrap();
    assert_eq!(actual.rules(), oracle.rules());
    state = script.frame(&mut actual, []);
    // Setting a rule does not leave the stop, so the marks stay.
    check_panels(&state, &oracle, &cpu, &before);
    // The same row takes it away again, and the list takes away the other.
    script.frame(
        &mut actual,
        [state.action(Role::Button, &row, Action::Click)],
    );
    assert_eq!(actual.rules().len(), 1);
    state = script.frame(&mut actual, []);
    let remove = "Remove #1  68000 $000100  main";
    script.frame(
        &mut actual,
        [state.action(Role::Button, remove, Action::Click)],
    );
    for rule in [id, 1] {
        oracle.clear_rule(rule).unwrap();
    }
    assert!(actual.rules().is_empty() && !actual.armed());
    state = script.frame(&mut actual, []);
    assert!(!state.contains("DBG") && marked(&state));
    assert_eq!(
        script.commands[4..],
        [
            Command::SetRule(rule),
            Command::Clear(id),
            Command::Clear(1)
        ]
    );
    // No rule is left, and an armed step alone still means the armed entry.
    script.key(&mut actual, Key::F10);
    oracle.step(StepUnit::Instruction { master: M68K }).unwrap();
    state = script.frame(&mut actual, []);
    assert!(state.contains("DBG") && oracle.armed() && oracle.rules().is_empty());
    assert_eq!(
        state.node(Role::Button, "Pause").1.keyboard_shortcut(),
        Some("F5")
    );
    assert!(state.node(Role::Button, "Step").1.is_disabled());
}

/// Frontend plan 8.1, Q54. The Z80 stops and the 68000 is wherever it was:
/// here in the idle clocks after MULU's last bus cycle, where its PC
/// register already names the BRA.S. The panel shows the session's
/// location, and a Step from it moves.
#[test]
fn a_cpu_that_did_not_stop_shows_the_instruction_its_next_step_retires() {
    let (mut script, mut actual, mut oracle) = stopped_at("mix", both_cpus);
    let [main, sound] = [oracle.cpus()[0], oracle.cpus()[1]];
    // The stop selected the Z80, and Step has the keyboard.
    let mut state = script.frame(&mut actual, []);
    assert_eq!(state.tree.focus, state.node(Role::Button, "Step").0);
    let selected = state.node(Role::RadioButton, "Z80").1.toggled();
    assert_eq!(selected, Some(Toggled::True));
    check_panels(&state, &oracle, &sound, &Registers::new());
    golden(
        &state,
        "ad778c07e89c6b6022cf409336985d893357147b9f6a037298d9508f9d8ab0cd",
    );
    // One Z80 step from the keyboard, on the CPU the stop selected. What
    // the 68000 held when the machine left that stop is what its panel
    // compares with.
    let mut before = registers(&oracle, &main);
    step_both(&mut script, &mut actual, &mut oracle, Z80);
    let unit = StepUnit::Instruction { master: Z80 };
    assert_eq!(script.commands, [Command::Step(unit)]);
    // Then Z80 steps, on the sessions alone, until the 68000 owes a
    // retirement. The workspace hears of every stop, as a driver tells it.
    let raw = |p: &DebugSession| registers(p, &main)["PC"];
    let mut steps = 0;
    while u64::from(oracle.location(M68K).unwrap().pc) == raw(&oracle) {
        steps += 1;
        assert!(steps < 4096, "the 68000 never stopped in its idle clocks");
        for session in [&mut actual, &mut oracle] {
            session.step(unit).unwrap();
        }
        let stop = until_stop(&mut oracle);
        let answer = run_to_stop(&mut script, &mut actual);
        assert_eq!(RunOutcome::Stopped(stop), answer);
    }
    state = script.frame(&mut actual, []);
    script.frame(
        &mut actual,
        [state.action(Role::RadioButton, "68000", Action::Click)],
    );
    state = script.frame(&mut actual, []);
    check_panels(&state, &oracle, &main, &before);
    let shown = oracle.location(M68K).unwrap();
    state.text(&format!("PC   {:06X}", raw(&oracle)));
    assert_ne!(u64::from(shown.pc), raw(&oracle));
    // The step retires the instruction the panel named.
    before = registers(&oracle, &main);
    let stop = step_both(&mut script, &mut actual, &mut oracle, M68K);
    state = script.frame(&mut actual, []);
    check_panels(&state, &oracle, &main, &before);
    check_log(&state, &oracle, &stop, "Step");
    assert_ne!(oracle.location(M68K).unwrap().pc, shown.pc);
}

/// A field step ends on a whole frame, which is not marked as partial.
/// The instruction step after it stops inside the next field, and the log
/// counts its ticks from that field's start.
#[test]
fn a_field_step_ends_on_a_whole_frame() {
    let (mut actual, mut oracle) = (native(), native());
    let mut script = UiScript::default();
    let mut state = script.frame(&mut actual, []);
    script.frame(
        &mut actual,
        [state.action(Role::Button, "Step field", Action::Click)],
    );
    let id = oracle.step(StepUnit::Field).unwrap();
    let stop = until_stop(&mut oracle);
    let answer = run_to_stop(&mut script, &mut actual);
    assert_eq!(RunOutcome::Stopped(stop.clone()), answer);
    state = script.frame(&mut actual, []);
    let whole = oracle.field().unwrap().info;
    assert!(stop.field_finalized && whole.complete && stop.cut == whole.end);
    assert!(!state.contains("Partial frame") && !state.contains("DBG"));
    assert_eq!(state.tree.focus, state.node(Role::Button, "Step").0);
    let next = whole.index + 1;
    state.text(&format!(
        "{:<18}{}  #{id:<3} {:<13}  VDP",
        format!("field {next} +0"),
        raster(&oracle),
        "Field end"
    ));
    let cpu = oracle.cpus()[0];
    let before = registers(&oracle, &cpu);
    let stop = step_both(&mut script, &mut actual, &mut oracle, M68K);
    state = script.frame(&mut actual, []);
    let field = oracle.field().unwrap().info;
    let at = stop.stops[0].at.edge;
    assert!(field.index == next && !field.complete && field.start.edge > 0);
    check_panels(&state, &oracle, &cpu, &before);
    check_log(&state, &oracle, &stop, "Step");
    assert_eq!(
        when(&oracle, at),
        format!("{:<18}", format!("field {next} +{}", at - field.start.edge))
    );
    let units = [StepUnit::Field, StepUnit::Instruction { master: M68K }];
    assert_eq!(script.commands, units.map(Command::Step));
}

#[test]
fn a_long_symbol_keeps_data_rows_on_one_line_and_toggleable() {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x7001, 0xffff, 0x60fa]);
    let mut session = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let name = "routine_λ".repeat(40);
    session
        .symbols()
        .add_map("long.sym", &format!("m68k 100 {name}"))
        .unwrap();
    session.break_at_label(&name).unwrap();
    let mut script = UiScript::default();
    run_to_stop(&mut script, &mut session);
    let cpu = session.cpus()[0];
    let rows = session.listing(M68K, 0x100, 3).unwrap();
    assert_eq!(rows[1].text, "DC.W $FFFF");
    let row_name = listing_name(&cpu, &rows[1]);
    let mut state = script.frame(&mut session, []);
    let bounds = |row: &ListingLine| {
        state
            .node(Role::Button, &listing_name(&cpu, row))
            .1
            .bounds()
            .unwrap()
    };
    let first = bounds(&rows[0]);
    let next = bounds(&rows[1]);
    assert!(first.y1 <= next.y0 && next.y1 - next.y0 < 40.);
    assert!(next.x1 <= f64::from(SIZE[0]));
    for toggled in [Toggled::False, Toggled::True] {
        assert_eq!(
            state.node(Role::Button, &row_name).1.toggled(),
            Some(toggled)
        );
        script.frame(
            &mut session,
            [state.action(Role::Button, &row_name, Action::Click)],
        );
        state = script.frame(&mut session, []);
    }
    assert_eq!(session.rules().len(), 1);
    assert_eq!(
        state.node(Role::Button, &row_name).1.toggled(),
        Some(Toggled::False)
    );
}

#[test]
fn memory_last_writer_is_selectable_and_opens_the_listing() {
    let mut session = native();
    let mut script = UiScript::default();
    let state = script.frame(&mut session, []);
    let toggle = state.node(Role::CheckBox, "Track last writer").1;
    assert_eq!(toggle.toggled(), Some(Toggled::False));
    script.frame(
        &mut session,
        [state.action(Role::CheckBox, "Track last writer", Action::Click)],
    );
    assert_eq!(
        script.commands.last(),
        Some(&Command::TrackLastWriter(true))
    );

    script.workspace.open_memory_window();
    script.memory_frame(&mut session, vec![]);
    let state = script.memory_frame(&mut session, vec![]);
    let state = script.memory_click(
        &mut session,
        &state,
        Role::Button,
        "Select byte at $FF0001, value $00",
    );
    state.text("Unknown before tracking started");

    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let state = script.memory_frame(&mut session, vec![]);
    let link = &state
        .tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == Role::Link
                && node.label().is_some_and(|label| {
                    label.starts_with(
                        "Last written by 68000 at PC $000104 (main+$4) value $02 at tick ",
                    )
                })
        })
        .expect("last-writer link with symbol, byte value, and effect time")
        .1;
    let label = link.label().unwrap();
    let state = script.memory_click(&mut session, &state, Role::Link, label);
    let view = script.workspace.view_request().capture(&session);
    assert_eq!(view.listing(M68K, 0x104, 2).unwrap()[0].pc, 0x104);

    let spaces = script.memory_click(&mut session, &state, Role::ComboBox, "Space");
    let state = script.memory_click(&mut session, &spaces, Role::Button, "68000 work RAM");
    let state = script.memory_click(
        &mut session,
        &state,
        Role::Button,
        "Select byte at $0001, value $02",
    );
    state.node(Role::Link, label);
}

#[test]
fn memory_windows_capture_logical_expressions_and_group_physical_bytes() {
    let mut session = native();
    let mut script = UiScript::default();
    script.workspace.open_memory_window();
    script.memory_frame(&mut session, vec![]);
    let mut state = script.memory_frame(&mut session, vec![]);
    state.node(Role::Window, "Memory");
    let field = state.node(Role::TextInput, "Go to").1;
    assert_eq!(field.placeholder(), Some("Address, symbol, or expression"));
    script.memory_frame(
        &mut session,
        vec![state.action(Role::TextInput, "Go to", Action::Focus)],
    );
    script.memory_frame(&mut session, vec![UiEvent::Text("m68k:main + 2".into())]);
    script.memory_frame(
        &mut session,
        [true, false]
            .map(|pressed| UiEvent::Key {
                key: Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .into(),
    );
    state = script.memory_frame(&mut session, vec![]);
    state.memory_row("000102  52 40 33 C0");

    let spaces = script.memory_click(&mut session, &state, Role::ComboBox, "Space");
    assert!(spaces.find(Role::Button, "SRAM").is_none());
    state = script.memory_click(&mut session, &spaces, Role::Button, "68000 work RAM");
    assert_eq!(
        state.node(Role::TextInput, "Go to").1.placeholder(),
        Some("Numeric offset (hex)")
    );
    let groups = script.memory_click(&mut session, &state, Role::ComboBox, "Grouping");
    state = script.memory_click(&mut session, &groups, Role::Button, "Word");
    state.memory_row("0000  0000 0000 ");

    let before = script
        .workspace
        .memory_view_request()
        .capture(session.probe().unwrap());
    script
        .workspace
        .command_result(&before, &Command::Continue, Ok(None));
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    script.workspace.set_running(false);
    state = script.memory_frame(&mut session, vec![]);
    assert_eq!(
        state.memory_row("0000  0002 0000 ").description(),
        Some("Changed since the last stop: 0001")
    );

    let groups = script.memory_click(&mut session, &state, Role::ComboBox, "Grouping");
    state = script.memory_click(&mut session, &groups, Role::Button, "Long");
    state.memory_row("0000  00020000 ");
    script.memory_frame(
        &mut session,
        vec![state.action(Role::TextInput, "Go to", Action::Focus)],
    );
    state = script.memory_frame(&mut session, vec![UiEvent::Text("FFFF".into())]);
    state = script.memory_click(&mut session, &state, Role::Button, "Go");
    state.memory_row("FFFF  00------ --------");

    script.workspace.open_memory_window();
    script.memory_frame(&mut session, vec![]);
    state = script.memory_frame(&mut session, vec![]);
    assert_eq!(
        state
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| { n.role() == Role::Window && n.label() == Some("Memory") })
            .count(),
        2
    );
    state.memory_row("FFFF  00------");
    state.memory_row("FF0000  00 02");
    state = script.memory_click(&mut session, &state, Role::Button, "Close window");
    assert_eq!(
        state
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| { n.role() == Role::Window && n.label() == Some("Memory") })
            .count(),
        1
    );
}

#[test]
fn memory_edits_and_paging_at_the_last_byte() {
    let mut session = TestPatternSession::new();
    let mut script = UiScript::default();
    let mut state = script.frame(&mut session, []);
    script.frame(
        &mut session,
        [state.action(Role::TextInput, "Memory address", Action::Focus)],
    );
    for _ in 0..2 {
        script.key(&mut session, Key::Backspace);
    }
    state = script.frame(&mut session, [UiEvent::Text("FF".into())]);
    let end = state
        .tree
        .nodes
        .iter()
        .find(|(_, n)| n.value().is_some_and(|v| v.starts_with("FF  ")))
        .unwrap();
    assert!(end.1.value().unwrap().matches("--").count() >= 15);
    for key in [Key::F5, Key::F10] {
        script.key(&mut session, key);
        assert!(script.commands.is_empty());
    }
    state = script.frame(&mut session, []);
    // Leaving the stop snapshots the partial final page too.
    script.frame(
        &mut session,
        [state.action(Role::Button, "Continue", Action::Click)],
    );
    state = script.frame(&mut session, []);
    script.frame(
        &mut session,
        [state.action(Role::Button, "Pause", Action::Click)],
    );
    state = script.frame(&mut session, []);
    for (button, address) in [("Page down", "FF"), ("Page up", "7F"), ("RAM", "00")] {
        script.frame(
            &mut session,
            [state.action(Role::Button, button, Action::Click)],
        );
        state = script.frame(&mut session, []);
        assert_eq!(
            state.node(Role::TextInput, "Memory address").1.value(),
            Some(address)
        );
    }
}

/// The review's case (reference 342): with Step rebound to F8 and Continue to
/// Ctrl+F6, the open workspace takes those keys, F10 and F5 no longer
/// reach it, and its buttons name the table's keys.
#[test]
fn the_workspace_follows_the_hotkey_table() {
    use top_ui::{
        game_list::GameId,
        shell::{Hotkey, KeyboardShortcut, RunningGame, SLOT_COUNT, SavedSlot, Shell, ShellModel},
    };
    let mut session = TestPatternSession::new();
    let mut shell = Shell::default();
    shell
        .hotkeys
        .bind(
            Hotkey::StepInstruction,
            Some(KeyboardShortcut::new(Modifiers::NONE, Key::F8)),
        )
        .unwrap();
    shell
        .hotkeys
        .bind(
            Hotkey::Continue,
            Some(KeyboardShortcut::new(Modifiers::CTRL, Key::F6)),
        )
        .unwrap();
    let mut workspace = Debugger::default();
    let mut bridge = UiBridge::default();
    let slots: [Option<SavedSlot<'_>>; SLOT_COUNT] = [const { None }; SLOT_COUNT];
    let model = ShellModel {
        game: Some(RunningGame {
            id: GameId(1),
            paused: true,
            slot_ready: true,
            debug_stop: false,
            video: None,
            slots: &slots,
        }),
        // Continue and Step answer their keys in the Developer view only.
        audience: top_ui::shell::Audience::Developer,
        ..Default::default()
    };
    let mut tick = 0;
    let mut press = |key: Key, modifiers: Modifiers| {
        tick += 1;
        let probe = session.probe().unwrap();
        let mut command = None;
        let mut out = bridge.run(
            UiInput {
                size: SIZE,
                scale: 1.,
                time: f64::from(tick) / 60.,
                focused: true,
            },
            [true, false].map(|pressed| UiEvent::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }),
            |ui| {
                let output = shell.show_with_debugger(ui, model, Some((&mut workspace, &*probe)));
                command = output.debug_command;
                assert!(output.commands.is_empty(), "{:?}", output.commands);
            },
        );
        out.textures.clear();
        (command, out.accessibility.unwrap())
    };
    assert_eq!(press(Key::F10, Modifiers::NONE).0, None);
    assert_eq!(press(Key::F5, Modifiers::NONE).0, None);
    let (step, tree) = press(Key::F8, Modifiers::NONE);
    assert!(matches!(step, Some(Command::Step(_))), "{step:?}");
    // Ctrl as the platform reports it: with `command` off macOS.
    let ctrl = top_ui::host_modifiers(Modifiers::CTRL, cfg!(target_os = "macos"));
    assert_eq!(press(Key::F6, ctrl).0, Some(Command::Continue));
    let state = State {
        tree,
        hash: String::new(),
        clipboard: None,
    };
    assert_eq!(
        state.node(Role::Button, "Step").1.keyboard_shortcut(),
        Some("F8")
    );
    assert!(
        state
            .node(Role::Button, "Continue")
            .1
            .keyboard_shortcut()
            .is_some_and(|text| text.contains("F6"))
    );
}

/// A host that still asks for the workspace in the Player view (a `KDebug`
/// halt, a stale flag) gets neither the workspace nor its Continue and Step
/// keys: the shell gate holds whatever the host passes.
#[test]
fn the_player_view_never_draws_the_workspace_or_takes_its_keys() {
    use top_ui::{
        game_list::GameId,
        shell::{Audience, RunningGame, SLOT_COUNT, SavedSlot, Shell, ShellModel},
    };
    let mut session = TestPatternSession::new();
    let mut shell = Shell::default();
    let mut workspace = Debugger::default();
    let mut bridge = UiBridge::default();
    let slots: [Option<SavedSlot<'_>>; SLOT_COUNT] = [const { None }; SLOT_COUNT];
    let model = ShellModel {
        game: Some(RunningGame {
            id: GameId(1),
            paused: true,
            slot_ready: true,
            debug_stop: false,
            video: None,
            slots: &slots,
        }),
        audience: Audience::Player,
        ..Default::default()
    };
    let mut tick = 0;
    let mut press = |key: Key| {
        tick += 1;
        let probe = session.probe().unwrap();
        let mut result = None;
        let mut out = bridge.run(
            UiInput {
                size: SIZE,
                scale: 1.,
                time: f64::from(tick) / 60.,
                focused: true,
            },
            [true, false].map(|pressed| UiEvent::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }),
            |ui| {
                let output = shell.show_with_debugger(ui, model, Some((&mut workspace, &*probe)));
                result = Some((output.debug_command, output.commands));
            },
        );
        out.textures.clear();
        let (command, commands) = result.expect("one pass");
        (command, commands, out.accessibility.unwrap())
    };
    for key in [Key::F5, Key::F10] {
        let (command, commands, tree) = press(key);
        assert_eq!(command, None, "{key:?}");
        assert!(commands.is_empty(), "{key:?}: {commands:?}");
        let state = State {
            tree,
            hash: String::new(),
            clipboard: None,
        };
        assert!(state.find(Role::Button, "Step").is_none(), "{key:?}");
        assert!(state.find(Role::Button, "Continue").is_none(), "{key:?}");
    }
}

/// Every label and value of one pass painted from `probe`.
fn painted(workspace: &mut Debugger, probe: &dyn Probe) -> Vec<String> {
    let mut bridge = UiBridge::default();
    let input = UiInput {
        size: SIZE,
        scale: 1.,
        time: 0.,
        focused: true,
    };
    let mut out = bridge.run(input, [], |ui| {
        workspace.show(ui, probe);
    });
    out.textures.clear();
    let tree = out.accessibility.unwrap();
    // A label's text is its value; its text runs repeat it.
    tree.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label)
        .filter_map(|(_, n)| n.value().map(str::to_owned))
        .collect()
}

/// The desktop paints from a `View` captured on the core thread. A label
/// breakpoint's row named its CPU "Unknown source" there (reference 334), while the
/// same row painted from the session named the 68000.
#[test]
fn a_captured_view_names_the_cpu_of_a_breakpoint() {
    let mut session = native();
    let id = session.break_at_label("main").unwrap();
    let mut workspace = Debugger::default();
    let view = workspace.view_request().capture(session.probe().unwrap());
    let row = |texts: &[String]| {
        texts
            .iter()
            .find(|t| t.starts_with(&format!("#{id:<3} ")))
            .cloned()
            .unwrap_or_else(|| panic!("no breakpoint row: {texts:?}"))
    };
    let from_view = row(&painted(&mut workspace, &view));
    let from_session = row(&painted(&mut workspace, session.probe().unwrap()));
    assert_eq!(from_view, from_session);
    assert!(
        from_view.starts_with(&format!("#{id:<3} 68000 $000100")),
        "{from_view}"
    );
    assert!(!from_view.contains("Unknown source"));
    assert_eq!(view.sources(), session.probe().unwrap().sources());
}

/// A pause is answered twice on the desktop. `Runtime::send` raises the
/// pause handle, so the running field stops at a chunk boundary with no
/// hit (`Stopped`), and then the command is admitted and replied to at the
/// same cut. The log wrote a line for each (reference 334). One pause is one line.
#[test]
fn one_pause_writes_one_line() {
    let mut session = native();
    let mut workspace = Debugger::default();
    let paused = |workspace: &mut Debugger, session: &mut DebugSession| {
        painted(workspace, session.probe().unwrap())
            .iter()
            .filter(|t| t.ends_with("  Paused"))
            .count()
    };
    let handle = session.pause_handle().unwrap();
    workspace.set_running(true);
    handle.request();
    let stop = run(&mut session);
    let RunOutcome::Stopped(reason) = &stop else {
        panic!("a requested pause stops the run: {stop:?}");
    };
    assert!(reason.stops.is_empty() && reason.device_errors.is_empty());
    workspace.observe(session.probe().unwrap(), &stop);
    let cut = session.probe().unwrap().pause().unwrap();
    assert_eq!(cut, reason.cut);
    workspace.command_result(session.probe().unwrap(), &Command::Pause, Ok(Some(cut)));
    assert_eq!(paused(&mut workspace, &mut session), 1);

    // Leave the stop and pause between runs, as `dispatch` does in process:
    // the reply alone answers, and writes the second line.
    workspace.command_result(session.probe().unwrap(), &Command::Continue, Ok(None));
    run(&mut session);
    workspace
        .dispatch(session.probe().unwrap(), &Command::Pause)
        .unwrap();
    assert_eq!(paused(&mut workspace, &mut session), 2);
    // A second answer for that cut adds nothing.
    let cut = session.cut();
    workspace.command_result(session.probe().unwrap(), &Command::Pause, Ok(Some(cut)));
    assert_eq!(paused(&mut workspace, &mut session), 2);
}

/// The desktop holds a stop until its debugger view arrives, so a quick
/// Continue can be admitted before the pause's own stop is observed: pause
/// reply, continue reply, then the stop. That wrote a second line (reference 337).
#[test]
fn a_pause_observed_after_a_quick_continue_writes_one_line() {
    let mut session = native();
    let mut workspace = Debugger::default();
    let handle = session.pause_handle().unwrap();
    workspace.set_running(true);
    run(&mut session);
    handle.request();
    let stop = run(&mut session);
    let RunOutcome::Stopped(reason) = &stop else {
        panic!("a requested pause stops the run: {stop:?}");
    };
    let cut = session.probe().unwrap().pause().unwrap();
    assert_eq!(cut, reason.cut);
    workspace.command_result(session.probe().unwrap(), &Command::Pause, Ok(Some(cut)));
    workspace.command_result(session.probe().unwrap(), &Command::Continue, Ok(None));
    workspace.observe(session.probe().unwrap(), &stop);
    let lines = painted(&mut workspace, session.probe().unwrap());
    let paused = lines.iter().filter(|t| t.ends_with("  Paused")).count();
    assert_eq!(paused, 1, "{lines:?}");
    // A pause after the machine moved on is a new line.
    run(&mut session);
    workspace
        .dispatch(session.probe().unwrap(), &Command::Pause)
        .unwrap();
    let lines = painted(&mut workspace, session.probe().unwrap());
    assert_eq!(lines.iter().filter(|t| t.ends_with("  Paused")).count(), 2);
}

#[test]
fn md_watchpoint_from_the_keyboard_reports_writer_and_effect() {
    let mut session = native();
    let mut script = UiScript::default();
    let view = script.workspace.view_request().capture(&session);
    assert_eq!(view.ram_write_watch(M68K), Some((0xe0_0000..=0xff_ffff, 3)));
    assert_eq!(view.ram_write_watch(Z80), Some((0..=0x3fff, 1)));
    let mut state = script.frame(&mut session, []);
    state.node(Role::Button, "Add watchpoint");
    for (name, value) in [("Address", "FF0000"), ("Through", "FF0001"), ("Value", "2")] {
        script.frame(
            &mut session,
            [state.action(Role::TextInput, name, Action::Focus)],
        );
        state = script.frame(&mut session, [UiEvent::Text(value.into())]);
    }
    script.key(&mut session, Key::Enter);
    let state = script.frame(&mut session, []);
    let (id, field) = state.node(Role::TextInput, "Value");
    assert_eq!((state.tree.focus, field.value()), (id, Some("")));
    assert_eq!(session.rules().len(), 1);
    let stop = until_stop(&mut session);
    let at = stop.stops[0].at.edge;
    let cut = stop.cut.edge;
    assert_eq!(at + 1, cut);
    script
        .workspace
        .observe(&session, &RunOutcome::Stopped(stop));
    let state = script.frame(&mut session, []);
    assert!(
        state.texts().iter().any(|(_, _, value)| value
            .is_some_and(|s| s.contains(&format!("effect {at}  cut {cut}"))
                && s.contains("$FF0000 = $02")
                && s.contains("PC $104")))
    );
}

#[test]
fn md_watchpoint_controls_expose_port_reads_and_instruction_starts() {
    use top_host_api::{AccessKind, AccessPhase, RuleAction};

    let mut rom = fixture::header();
    // MOVE.B $A10001,D0 / NOP / BRA.S $
    fixture::emit(&mut rom, &[0x1039, 0x00a1, 0x0001, 0x4e71, 0x60fe]);
    let mut session = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let mut script = UiScript::default();

    let mut state = script.frame(&mut session, []);
    for control in ["Read", "Write", "Execute", "RAM", "Port"] {
        state.node(Role::Button, control);
    }
    for control in ["Read", "Port"] {
        let click = state.action(Role::Button, control, Action::Click);
        state = script.frame(&mut session, [click]);
    }
    assert!(state.texts().iter().any(|(_, _, value)| {
        value.is_some_and(|text| text.ends_with("Add one rule per mirror."))
    }));
    let focus = state.action(Role::TextInput, "Address", Action::Focus);
    script.frame(&mut session, [focus]);
    script.frame(&mut session, [UiEvent::Text("A10001".into())]);
    script.key(&mut session, Key::Enter);
    assert!(matches!(
        session.rules()[0].1.selector,
        RuleSelector::Access {
            kind: AccessKind::Read, phase: AccessPhase::Post, ref addresses, ..
        } if addresses == &(0xa1_0001..=0xa1_0001)
    ));

    let state = script.frame(&mut session, []);
    let click = state.action(Role::Button, "Execute", Action::Click);
    script.frame(&mut session, [click]);
    let state = script.frame(&mut session, []);
    assert!(state.find(Role::TextInput, "Value").is_none());
    assert!(state.contains("Match the PC at instruction start."));
    let click = state.action(Role::Button, "Mark", Action::Click);
    let state = script.frame(&mut session, [click]);
    let focus = state.action(Role::TextInput, "Address", Action::Focus);
    script.frame(&mut session, [focus]);
    script.frame(&mut session, [UiEvent::Text("106".into())]);
    script.key(&mut session, Key::Enter);
    assert!(matches!(
        session.rules()[1].1.selector,
        RuleSelector::Access {
            kind: AccessKind::Execute,
            value: None,
            lanes: 0,
            action: RuleAction::Mark,
            ..
        }
    ));
    let stop = until_stop(&mut session);
    script
        .workspace
        .observe(&session, &RunOutcome::Stopped(stop));
    let state = script.frame(&mut session, []);
    for expected in ["$A10001 = $A0 · After read", "$106 · Instruction start"] {
        assert!(
            state
                .texts()
                .iter()
                .any(|(_, _, value)| { value.is_some_and(|text| text.contains(expected)) })
        );
    }
}

#[test]
fn navigation_shortcuts_history_link_and_captured_listing() {
    let mut rom = fixture::header();
    // BSR $23C / BRA.S $224, then RTS at $23C.
    rom[4..8].copy_from_slice(&0x224_u32.to_be_bytes());
    rom.resize(0x224, 0);
    fixture::emit(&mut rom, &[0x6116, 0x60fc]);
    rom.resize(0x23c, 0);
    fixture::emit(&mut rom, &[0x4e75]);
    let mut session = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    session.symbols().add_elf("source.elf", SOURCE_ELF).unwrap();
    session
        .step(StepUnit::RunTo {
            master: M68K,
            pc: 0x224,
        })
        .unwrap();
    let mut script = UiScript::default();
    run_to_stop(&mut script, &mut session);
    let controls = script.frame(&mut session, []);
    for (name, shortcut) in [
        ("Step over", "F11"),
        ("Step out", "Shift+F11"),
        ("Run to cursor", "Ctrl+F10"),
    ] {
        assert_eq!(
            controls.node(Role::Button, name).1.keyboard_shortcut(),
            Some(shortcut)
        );
    }
    script.key(&mut session, Key::F11);
    assert_eq!(
        script.commands.last(),
        Some(&Command::Step(StepUnit::Over { master: M68K }))
    );
    run_to_stop(&mut script, &mut session);
    assert_eq!(session.location(M68K).unwrap().pc, 0x226);
    let state = script.frame(&mut session, []);
    let jump = state.action(Role::Link, "Call  $00023C  SP $FFFFEC", Action::Click);
    script.frame(&mut session, [jump]);
    let view = script.workspace.view_request().capture(&session);
    assert_eq!(view.call_history(M68K), session.call_history(M68K));
    assert_eq!(view.listing(M68K, 0x23c, 1).unwrap()[0].pc, 0x23c);
    assert_eq!(view.location(M68K).unwrap().pc, 0x226);
    assert!(matches!(
        view.source_view(M68K, Some(0x226), false),
        Some(top_host_api::SourceView::Excerpt {
            current_line: 12,
            ..
        })
    ));
    for (key, modifiers, unit, expected) in [
        (
            Key::F10,
            top_ui::host_modifiers(Modifiers::CTRL, cfg!(target_os = "macos")),
            StepUnit::RunTo {
                master: M68K,
                pc: 0x23c,
            },
            0x23c,
        ),
        (
            Key::F11,
            Modifiers::SHIFT,
            StepUnit::Out { master: M68K },
            0x226,
        ),
    ] {
        script.frame(
            &mut session,
            [true, false].map(|pressed| UiEvent::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }),
        );
        assert_eq!(script.commands.last(), Some(&Command::Step(unit)));
        run_to_stop(&mut script, &mut session);
        assert_eq!(session.location(M68K).unwrap().pc, expected);
        assert!(session.rules().is_empty());
    }
}

const SOURCE_FIXTURE: &str = "/build/source-lines/source.c";
const SOURCE_ELF: &[u8] = include_bytes!("../../top-probe/tests/fixtures/source-lines/dwarf5.elf");

fn source_session(load_text: bool) -> (UiScript, DebugSession) {
    let mut rom = fixture::header();
    rom[4..8].copy_from_slice(&0x23c_u32.to_be_bytes());
    rom.resize(0x23c, 0);
    fixture::emit(&mut rom, &[0x4e71; 7]); // NOP through the first source range
    fixture::emit(&mut rom, &[0x60f0]); // BRA.S back to $23C
    let mut session = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    session.symbols().add_elf("source.elf", SOURCE_ELF).unwrap();
    session.symbols().load_sources(|_, _, _| {
        if load_text {
            Ok(include_str!("../../top-probe/tests/fixtures/source-lines/source.c").into())
        } else {
            Err("Cannot read source.c".into())
        }
    });
    let entry = session
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc: 0x23c },
        })
        .unwrap();
    let mut script = UiScript {
        capture_view: true,
        ..UiScript::default()
    };
    run_to_stop(&mut script, &mut session);
    session.clear_rule(entry).unwrap();
    (script, session)
}

#[test]
fn source_gutter_highlights_current_line_and_interleaves_disassembly() {
    let (mut script, mut session) = source_session(true);
    let mut state = script.frame(&mut session, []);
    assert_eq!(
        state.text("   15          total++;").description(),
        Some("Current source line"),
    );
    let toggle = state.action(Role::CheckBox, "Interleave disassembly", Action::Click);
    script.frame(&mut session, [toggle]);
    script.frame(&mut session, []);
    let state_after_scroll = script.frame(&mut session, []);
    let checkbox = state_after_scroll
        .node(Role::CheckBox, "Interleave disassembly")
        .1
        .bounds()
        .unwrap();
    let current = state_after_scroll
        .text("   15          total++;")
        .bounds()
        .unwrap();
    assert!(current.y0 > checkbox.y1 && current.y1 <= checkbox.y1 + 225.);
    state = state_after_scroll;

    assert!(state.texts().iter().any(|(role, _, value)| {
        *role == Role::Label
            && value.is_some_and(|text| text.contains("00023C") && text.contains("NOP"))
    }));
    let set = format!("Set breakpoint at {SOURCE_FIXTURE}:14");
    let remove = format!("Remove breakpoint at {SOURCE_FIXTURE}:14");
    script.frame(
        &mut session,
        [state.action(Role::Button, &set, Action::Focus)],
    );
    script.key(&mut session, Key::Enter);
    state = script.frame(&mut session, []);
    assert!(state.contains("Bound to line 15"));
    assert_eq!(
        state.node(Role::Button, &remove).1.toggled(),
        Some(Toggled::True)
    );
    let remove_bound = format!("Remove breakpoint at {SOURCE_FIXTURE}:15");
    assert_eq!(
        state.node(Role::Button, &remove_bound).1.toggled(),
        Some(Toggled::True)
    );
    script.frame(
        &mut session,
        [state.action(Role::Button, &remove_bound, Action::Click)],
    );
    assert!(session.rules().is_empty());
}

#[test]
fn typed_source_breakpoint_survives_missing_text_and_stops_at_every_pc() {
    let (mut script, mut session) = source_session(false);
    let state = script.frame(&mut session, []);
    assert!(state.contains("Cannot read source.c"));
    script.frame(
        &mut session,
        [state.action(Role::TextInput, "Break at", Action::Focus)],
    );
    script.frame(&mut session, [UiEvent::Text("source.c:14".into())]);
    script.key(&mut session, Key::Enter);
    let [(id, rule)] = &session.rules()[..] else {
        panic!("one source breakpoint group");
    };
    assert_eq!(
        rule.selector,
        RuleSelector::SourceLine {
            file: SOURCE_FIXTURE.into(),
            line: 14,
            bound_line: Some(15)
        }
    );

    let exact = |file: &str| Rule {
        source: M68K,
        selector: RuleSelector::SourceLine {
            file: file.into(),
            line: 15,
            bound_line: None,
        },
    };
    assert_eq!(session.set_rule(exact("source.c")), Ok(*id));

    // The second ELF names the same machine code through a different file.
    let mut alias = SOURCE_ELF.to_vec();
    for index in 0..alias.len() - b"source.c".len() {
        if alias[index..].starts_with(b"source.c") {
            alias[index..index + b"source.c".len()].copy_from_slice(b"second.c");
        }
    }
    assert!(
        session
            .symbols()
            .add_elf("alias.elf", &alias)
            .unwrap()
            .is_empty()
    );
    assert_eq!(session.set_rule(exact("second.c")), Ok(*id));
    assert_eq!(session.rules().len(), 1);

    let mut reached = Vec::new();
    for _ in 0..3 {
        let stop = until_stop(&mut session);
        assert_eq!(stop.stops.len(), 1);
        assert_eq!(stop.stops[0].rule_id, *id);
        reached.push(stop.stops[0].location.as_ref().unwrap().pc);
    }
    assert!(reached.windows(2).all(|pair| pair[0] != pair[1]));
    reached.sort_unstable();
    reached.dedup();
    assert_eq!(reached, [0x23c, 0x24a]);
    session.clear_rule(*id).unwrap();
    assert!(!session.armed());
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
}

#[test]
fn kdebug_console_toggle_copy_and_clear_are_accessible() {
    let mut rom = fixture::header();
    for word in [0x9e48, 0x9e69, 0x9e00, 0x9d00] {
        fixture::write(&mut rom, 0xc0_0004, word, true);
    }
    fixture::emit(&mut rom, &[0x60fe]);
    let mut session = DebugSession::new(fixture::machine(Board::EARLY_NTSC, &rom, 1));
    let mut script = UiScript {
        capture_view: true,
        ..UiScript::default()
    };
    let state = script.frame(&mut session, []);
    let open = state.action(Role::Button, "KDebug console", Action::Click);
    script.frame(&mut session, [open]);
    let state = script.frame(&mut session, []);
    let toggle = state.action(Role::CheckBox, "Capture KDebug output", Action::Click);
    script.frame(&mut session, [toggle]);
    assert_eq!(script.commands, [Command::SetKDebugConsole(true)]);

    let state = script.frame(&mut session, []);
    let close = state.action(Role::Button, "Close window", Action::Click);
    script.frame(&mut session, [close]);
    assert!(session.kdebug_console().unwrap().enabled);

    let stop = run_to_stop(&mut script, &mut session);
    assert!(matches!(stop, RunOutcome::Stopped(_)));
    let view = session.kdebug_console().unwrap();
    let line = format!("[{} MD ticks] Hi", view.lines[0].at.edge);
    let state = script.frame(&mut session, []);
    assert!(state.find(Role::Window, "Console").is_none());
    let open = state.action(Role::Button, "KDebug console", Action::Click);
    script.frame(&mut session, [open]);
    let state = script.frame(&mut session, []);
    state.node(Role::Group, "KDebug output with MD tick timestamps");
    state.text(&line);
    let copy = state.action(Role::Button, "Copy all", Action::Click);
    let clear = state.action(Role::Button, "Clear", Action::Click);
    assert_eq!(
        script.frame(&mut session, [copy]).clipboard,
        Some(format!("{line}\n")),
    );
    script.frame(&mut session, [clear]);
    assert_eq!(script.commands.last(), Some(&Command::ClearKDebugConsole));
    assert!(session.kdebug_console().unwrap().lines.is_empty());
    let state = script.frame(&mut session, []);
    state.text("Waiting for KDebug output.");
}

#[test]
fn z80_source_breakpoint_from_the_entry_stops_and_shows_the_source() {
    let (mut script, mut session, _) = stopped_at("mix", both_cpus);
    session
        .symbols()
        .add_sjasmplus_sld(
            "sound.sld",
            concat!(
                "|SLD.data.version|1\n",
                "sound.asm|1||0|0|0|T|\n",
                "sound.asm|2||0|0|1|T|\n"
            ),
        )
        .unwrap();
    session
        .symbols()
        .load_sources(|_, _, _| Ok("mix: inc a\n    jr mix\n".into()));
    let state = script.frame(&mut session, []);
    assert!(state.contains("sound.asm:1"));
    script.frame(
        &mut session,
        [state.action(Role::TextInput, "Break at", Action::Focus)],
    );
    script.frame(&mut session, [UiEvent::Text("sound.asm:2".into())]);
    script.key(&mut session, Key::Enter);
    assert!(session.rules().iter().any(|(_, rule)| {
        rule.source == Z80
            && matches!(
                rule.selector,
                RuleSelector::SourceLine {
                    bound_line: Some(2),
                    ..
                }
            )
    }));
    let RunOutcome::Stopped(stop) = run_to_stop(&mut script, &mut session) else {
        unreachable!();
    };
    assert_eq!(stop.stops[0].source, Z80);
    assert_eq!(session.location(Z80).unwrap().pc, 1);
    let state = script.frame(&mut session, []);
    assert!(state.contains("sound.asm:2"));
}

#[test]
fn symbol_browser_filters_for_the_selected_cpu_and_activates_actions_from_the_keyboard() {
    let (mut script, mut session, _) = stopped_at("mix", both_cpus);
    session
        .symbols()
        .add_z80_symbols("sound.sym", "loop_tail: EQU 0x00000001\n")
        .unwrap();
    script.workspace.set_symbols(session.symbols());
    script.capture_view = true;
    let state = script.frame(&mut session, []);
    let toggle = state.action(Role::DisclosureTriangle, "Symbols", Action::Click);
    script.frame(&mut session, [toggle]);
    let state = script.frame(&mut session, []);
    assert!(state.contains("$0000  mix  ·  both.sym"));
    assert!(!state.contains("$000100  boot  ·  both.sym"));
    script.frame(
        &mut session,
        [state.action(Role::TextInput, "Search symbols", Action::Focus)],
    );
    script.frame(&mut session, [UiEvent::Text("TAIL".into())]);
    let state = script.frame(&mut session, []);
    assert!(!state.contains("$0000  mix  ·  both.sym"));
    script.frame(
        &mut session,
        [state.action(
            Role::Button,
            "$0001  loop_tail  ·  sound.sym",
            Action::Focus,
        )],
    );
    script.key(&mut session, Key::Enter);

    let state = script.frame(&mut session, []);
    golden(
        &state,
        "91fcee3a3bc4db28e748f5d3f8c5fc4d266d8c2c243fa2406b19b30e1219ed8e",
    );
    script.frame(
        &mut session,
        [state.action(Role::Button, "Jump to listing for loop_tail", Action::Focus)],
    );
    script.key(&mut session, Key::Enter);
    let state = script.frame(&mut session, []);
    assert!(state.contains("Follow PC"));
    assert!(state.contains("Cursor $0001 · Right-click or use ↑ ↓ to move"));
    script.frame(
        &mut session,
        [state.action(Role::Button, "Set breakpoint for loop_tail", Action::Focus)],
    );
    script.key(&mut session, Key::Enter);
    assert_eq!(
        script.commands.last(),
        Some(&Command::SetRule(Rule {
            source: Z80,
            selector: RuleSelector::Instruction { pc: 1 },
        }))
    );
    let state = script.frame(&mut session, []);
    script.frame(
        &mut session,
        [state.action(Role::Button, "Open in memory for loop_tail", Action::Focus)],
    );
    script.key(&mut session, Key::Enter);
    assert!(script.workspace.memory_windows_open());
    script.memory_frame(&mut session, vec![]);
    let state = script.memory_frame(&mut session, vec![]);
    state.memory_row("0001");

    script.workspace.clear_symbols();
    let state = script.frame(&mut session, []);
    assert!(state.find(Role::DisclosureTriangle, "Symbols").is_none());
}

fn tool_click(
    script: &mut UiScript,
    session: &mut dyn CoreSession,
    state: &State,
    label: &str,
) -> State {
    let (id, _) = state
        .tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label) && n.supports_action(Action::Click))
        .unwrap_or_else(|| panic!("missing tool {label}: {:?}", state.texts()));
    script.frame(
        session,
        [UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: *id,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    script.frame(session, [])
}

#[test]
fn workspace_tools_capture_only_the_requested_md_panel() {
    let mut session = native();
    let mut script = UiScript {
        capture_view: true,
        ..UiScript::default()
    };
    let initial = script.frame(&mut session, []);
    let mut state = tool_click(&mut script, &mut session, &initial, "Audio");
    assert!(state.contains("YM2612"));
    assert_ne!(initial.hash, state.hash);
    assert!(!session.armed());
    for name in ["DMA / FIFO", "Bus / IRQ", "Raster", "Profiler"] {
        state = tool_click(&mut script, &mut session, &state, name);
        assert!(!state.contains("YM2612"));
        state = tool_click(&mut script, &mut session, &state, "Start capture");
        assert!(state.contains("Clear history"));
        state = tool_click(&mut script, &mut session, &state, "Stop capture");
    }
    state = tool_click(&mut script, &mut session, &state, "Trace");
    state = tool_click(&mut script, &mut session, &state, "Start trace");
    assert!(session.trace_config().is_some());
    state = tool_click(&mut script, &mut session, &state, "Stop and discard");
    state = tool_click(&mut script, &mut session, &state, "Code / data");
    state = tool_click(&mut script, &mut session, &state, "Start logging");
    assert!(session.cdl_config().is_some());
    state = tool_click(&mut script, &mut session, &state, "Stop and discard");
    state = tool_click(&mut script, &mut session, &state, "GDB");
    assert!(state.contains("Start GDB server"));
    assert!(!session.armed());
}

#[test]
fn workspace_search_freezes_a_sample_and_exposes_it_in_edits() {
    let mut session = native();
    let mut script = UiScript {
        capture_view: true,
        ..UiScript::default()
    };
    let initial = script.frame(&mut session, []);
    let mut state = tool_click(&mut script, &mut session, &initial, "Search");
    script.frame(
        &mut session,
        [state.action(Role::Button, "Start unknown", Action::Focus)],
    );
    script.key(&mut session, Key::Enter);
    state = script.frame(&mut session, []);
    state = tool_click(&mut script, &mut session, &state, "Next");
    state = tool_click(&mut script, &mut session, &state, "Freeze $000020");
    assert_eq!(session.freezes()[0].address, 32);
    state = tool_click(&mut script, &mut session, &state, "Edit & freeze");
    let remove = format!(
        "Remove freeze #{} · 68000 work RAM $000020",
        session.freezes()[0].id
    );
    tool_click(&mut script, &mut session, &state, &remove);
    assert!(session.freezes().is_empty());
}

/// `testroms/a2600/beam.s` without the fill and the vectors: the one expression
/// the `top-session` event viewer test also includes.
const BEAM_CODE: &[u8] = include!("../../../testroms/a2600/beam_code.in");

fn atari_beam() -> top_session::A2600Session {
    let mut image = vec![0xea; 4096];
    image[..BEAM_CODE.len()].copy_from_slice(BEAM_CODE);
    image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    top_session::A2600Session::new(
        top_session::A2600Settings::new(top_core::a2600::Config::default()),
        image.into(),
        None,
        std::num::NonZeroU64::MIN,
    )
    .unwrap()
}

fn shows(state: &State, fragment: &str) -> bool {
    state.tree.nodes.iter().any(|(_, node)| {
        node.value().is_some_and(|value| value.contains(fragment))
            || node.label().is_some_and(|label| label.contains(fragment))
    })
}

/// Frames: the empty panel, the captured grid, the event list and the budget.
/// `TOP_UI_DUMP=<dir>` writes each one.
#[test]
fn atari_event_viewer_shows_the_grid_the_list_and_the_budget() {
    let mut session = atari_beam();
    let mut script = UiScript {
        capture_view: true,
        ..UiScript::default()
    };
    let initial = script.frame(&mut session, []);
    let mut state = tool_click(&mut script, &mut session, &initial, "Events");
    assert!(state.contains("Start capture"), "{:?}", state.texts());
    tool_click(&mut script, &mut session, &state, "Start capture");
    assert_eq!(session.a2600_events_tracking(), Some(true));
    for _ in 0..3 {
        assert_eq!(run(&mut session), RunOutcome::FrameDone);
    }
    state = script.frame(&mut session, []);
    assert!(state.contains("Stop capture"), "{:?}", state.texts());
    assert!(shows(&state, "events shown"), "{:?}", state.texts());
    assert!(shows(&state, "Select a mark"), "{:?}", state.texts());
    state = tool_click(&mut script, &mut session, &state, "Event list");
    assert!(shows(&state, "VBLANK"), "{:?}", state.texts());
    assert!(shows(&state, "WSYNC"), "{:?}", state.texts());
    state = tool_click(&mut script, &mut session, &state, "Cycle budget");
    assert!(shows(&state, "Cycles used"), "{:?}", state.texts());
    assert!(shows(&state, "Kernel"), "{:?}", state.texts());
    state = tool_click(&mut script, &mut session, &state, "Stop capture");
    assert_eq!(session.a2600_events_tracking(), Some(false));
    assert!(state.contains("Start capture"));
}

/// An Atari 2600 whose program lights playfield cells and then spins. No sync
/// pulse: every field ends at the ceiling.
fn a2600() -> top_session::A2600Session {
    let mut rom = vec![0xea; 4096];
    // LDA #$FF / STA PF1 / LDA #$1E / STA COLUPF / JMP $F008
    let code = [
        0xa9, 0xff, 0x85, 0x0e, 0xa9, 0x1e, 0x85, 0x08, 0x4c, 0x08, 0xf0,
    ];
    rom[..code.len()].copy_from_slice(&code);
    rom[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    top_session::A2600Session::new(
        top_session::A2600Settings::new(top_core::a2600::Config::default()),
        rom.into(),
        None,
        std::num::NonZeroU64::MIN,
    )
    .unwrap()
}

/// Gallery case: `a2600_debug_render_panel_turns_the_render_on_and_paints_its_frame`
/// dumps the panel before and after the frame arrives, then in the raw view.
#[test]
fn a2600_debug_render_panel_turns_the_render_on_and_paints_its_frame() {
    let mut session = a2600();
    let mut script = UiScript {
        capture_view: true,
        ..UiScript::default()
    };
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    let initial = script.frame(&mut session, []);
    let mut state = tool_click(&mut script, &mut session, &initial, "Debug render");
    assert!(state.contains("Show the debug render"));
    assert!(!state.contains("Picture window"));
    assert!(!session.a2600_render().unwrap().enabled);
    state = tool_click(&mut script, &mut session, &state, "Show the debug render");
    assert!(session.a2600_render().unwrap().enabled);
    assert!(state.contains("Run a field to see the frame."));
    assert_eq!(run(&mut session), RunOutcome::FrameDone);
    state = script.frame(&mut session, []);
    assert!(state.contains("Picture window"));
    assert!(!state.contains("Run a field to see the frame."));
    assert!(session.a2600_render_frame().is_ok());
    state = tool_click(&mut script, &mut session, &state, "Every colour clock");
    assert!(session.a2600_render().unwrap().raw);
    state = tool_click(&mut script, &mut session, &state, "PF");
    assert!(!session.a2600_render().unwrap().visible[5]);
    state = tool_click(&mut script, &mut session, &state, "Show the debug render");
    assert!(!session.a2600_render().unwrap().enabled);
    assert!(!state.contains("Picture window"));
    assert!(!session.armed());
}

/// The layout presets (UX-A6) land on the same panel of the same session
/// every time, and a panel chosen by hand leaves the preset.
#[test]
fn layout_presets_switch_the_workspace_panel() {
    use top_ui::debugger::DebuggerPreset;
    let mut session = native();
    let mut script = UiScript {
        capture_view: true,
        ..UiScript::default()
    };
    let initial = script.frame(&mut session, []);
    assert!(!initial.contains("YM2612"));
    assert_eq!(script.workspace.preset(), None);
    let mut arrange = |script: &mut UiScript, preset: DebuggerPreset| {
        script.workspace.apply_preset(preset);
        assert_eq!(script.workspace.preset(), Some(preset));
        // The next view carries the preset's panel.
        script.frame(&mut session, []);
        script.frame(&mut session, [])
    };
    let audio = arrange(&mut script, DebuggerPreset::Audio);
    assert!(audio.contains("YM2612"), "{:#?}", audio.texts());
    let graphics = arrange(&mut script, DebuggerPreset::Graphics);
    assert!(!graphics.contains("YM2612"));
    // The raster panel's capture control.
    assert!(graphics.find(Role::Button, "Start capture").is_some());
    let debug = arrange(&mut script, DebuggerPreset::Debug);
    assert!(!debug.contains("YM2612"));
    assert!(
        debug
            .tree
            .nodes
            .iter()
            .any(|(_, node)| { node.role() == Role::Heading && node.value() == Some("Listing") })
    );
    let again = arrange(&mut script, DebuggerPreset::Audio);
    assert!(again.contains("YM2612"));
    tool_click(&mut script, &mut session, &again, "Trace");
    assert_eq!(script.workspace.preset(), None);
}

/// The shell draws the presets above the workspace in the Developer view,
/// as one radio group, and a click arranges the workspace.
#[test]
fn the_shell_heads_the_workspace_with_the_layout_presets() {
    use top_ui::{
        debugger::DebuggerPreset,
        game_list::GameId,
        shell::{Audience, RunningGame, SLOT_COUNT, SavedSlot, Shell, ShellModel},
    };
    let mut session = TestPatternSession::new();
    let mut shell = Shell::default();
    let mut workspace = Debugger::default();
    let mut bridge = UiBridge::default();
    let slots: [Option<SavedSlot<'_>>; SLOT_COUNT] = [const { None }; SLOT_COUNT];
    let model = ShellModel {
        game: Some(RunningGame {
            id: GameId(1),
            paused: true,
            slot_ready: true,
            debug_stop: false,
            video: None,
            slots: &slots,
        }),
        audience: Audience::Developer,
        ..Default::default()
    };
    let mut pass = |tick: u32, events: Vec<UiEvent>, workspace: &mut Debugger| {
        let probe = session.probe().unwrap();
        let mut out = bridge.run(
            UiInput {
                size: SIZE,
                scale: 1.,
                time: f64::from(tick) / 60.,
                focused: true,
            },
            events,
            |ui| {
                let _ = shell.show_with_debugger(ui, model, Some((&mut *workspace, &*probe)));
            },
        );
        out.textures.clear();
        State {
            tree: out.accessibility.unwrap(),
            hash: String::new(),
            clipboard: None,
        }
    };
    let state = pass(1, Vec::new(), &mut workspace);
    state.node(Role::RadioGroup, "Layout");
    for preset in DebuggerPreset::ALL {
        let (_, button) = state.node(Role::RadioButton, &preset.label());
        assert!(button.supports_action(Action::Click), "{preset:?}");
    }
    let click = state.action(Role::RadioButton, "Graphics", Action::Click);
    pass(2, vec![click], &mut workspace);
    assert_eq!(workspace.preset(), Some(DebuggerPreset::Graphics));
}
