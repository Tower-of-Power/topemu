// SPDX-License-Identifier: MPL-2.0
//! Debugger workspace. The driver admits commands between runs and reports each run outcome.
//!
//! Every value painted here is read from the probe in the pass that paints
//! it. The workspace keeps two things of its own: the stop log, which is a
//! record of past answers, and the answers of the last stop, which only
//! decide what is drawn as changed (frontend plan 8.1, Q55).
mod a7800_source;
mod console;
mod hardware;
mod interrupt_breaks;
mod memory;
mod source;
mod symbols;
mod tools;
mod view;
mod watch;
pub use tools::jag::{Page as JagPage, Save as JagSave, Viewers as JagViewers};
pub use tools::neo_system::NeoSystemPanel;
pub use tools::tdo_audio::TdoAudioPanel;
pub use tools::tdo_portfolio::TdoPortfolioPanel;
pub use tools::tdo_system::TdoSystemPanels;
pub use tools::tdo_video::{TdoVideoOverlay, TdoVideoPanel, TdoVideoTab};
pub use tools::ym2610::Ym2610Panel;
pub use view::{View, ViewRequest};

use crate::ListFocus;
use egui::{
    Button, Color32, FontId, Key, KeyboardShortcut, Label, Modifiers, Response, Role, ScrollArea,
    TextEdit, TextFormat, TextStyle, Ui, accesskit::Live, text::LayoutJob,
};
use std::collections::{HashMap, VecDeque};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, DebugStop, Diagnostic, ListingLine, Location, Probe, Rule,
    RuleId, RuleSelector, RunOutcome, SourceId, StepUnit, StopDetail, StopReason, Time,
};
use top_i18n::t;

const LISTING_ROWS: usize = 12;
const MEMORY_ROWS: u64 = 8;
const LOG_LINES: usize = 256;
/// What a screen reader is told about a value drawn in the changed colour.
pub const CHANGED: &str = "Changed since the last stop";
/// What a screen reader is told about the row the next step retires.
pub const NEXT: &str = "Next instruction";

/// SNES audio formats exported by the debugger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesAudioFormat {
    Wav,
    Pcm,
    Spc,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    BreakAtLabel(String),
    Workspace(top_host_api::WorkspaceCommand),
    StartGdb {
        port: u16,
        allow_writes: bool,
    },
    StopGdb,
    TrackLastWriter(bool),
    SetKDebugConsole(bool),
    ClearKDebugConsole,
    SetRule(Rule),
    ReplaceRule(RuleId, Rule),
    Clear(RuleId),
    Continue,
    Pause,
    Step(StepUnit),
    /// Save a PNG a hardware viewer built. The host shows the file dialog.
    SavePng {
        name: String,
        bytes: Vec<u8>,
    },
    /// Save a VGM or VGZ capture the YM2610 panel built. The host shows the file dialog.
    SaveVgm {
        name: String,
        bytes: Vec<u8>,
        compressed: bool,
    },
    /// Save a copy of the development cartridge files through the host's dialog.
    SaveJagFiles(Vec<(String, Vec<u8>)>),
    /// Save a SNES audio export through the host's file dialog.
    SaveSnesAudio {
        name: String,
        bytes: Vec<u8>,
        format: SnesAudioFormat,
    },
}

/// The shortcuts the workspace takes while it is shown, except in text
/// fields. The defaults are the plan's (section 6). A shell with a binding
/// table writes its own here before each pass; `None` is a cleared binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Keys {
    /// Continue when stopped, pause when running.
    pub run: Option<KeyboardShortcut>,
    /// Step one instruction on the selected CPU.
    pub step: Option<KeyboardShortcut>,
    pub over: Option<KeyboardShortcut>,
    pub out: Option<KeyboardShortcut>,
    pub run_to: Option<KeyboardShortcut>,
}
impl Default for Keys {
    fn default() -> Self {
        Self {
            run: Some(KeyboardShortcut::new(Modifiers::NONE, Key::F5)),
            step: Some(KeyboardShortcut::new(Modifiers::NONE, Key::F10)),
            over: Some(KeyboardShortcut::new(Modifiers::NONE, Key::F11)),
            out: Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::F11)),
            run_to: Some(KeyboardShortcut::new(Modifiers::CTRL, Key::F10)),
        }
    }
}

/// A layout preset of the workspace (UX-A6, #1037): which of the session's
/// panels the workspace shows. The shell draws the presets above the
/// workspace and lists them in the Developer view's command palette.
///
/// A preset is resolved against the panels the session offers, in a fixed
/// order, so the same session always lands on the same panel:
///
/// 1. `Debug`: the CPU workspace (registers, memory, listing, breakpoints
///    and the stop log), following the program counter.
/// 2. `Graphics`: the first offered of Raster (Mega Drive), LSPC (Neo
///    Geo), Hardware on its Graphics page (Neo Geo Pocket), Debug render
///    and TIA objects (Atari 2600) and DMA / FIFO; else the CPU workspace.
/// 3. `Audio`: the first offered of Audio (Mega Drive), YM2610 (Neo Geo),
///    Hardware on its Sound page (Neo Geo Pocket) and TIA sound (Atari
///    2600); else the CPU workspace.
///
/// Choosing a panel by hand afterwards leaves the preset.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum DebuggerPreset {
    #[default]
    Debug,
    Graphics,
    Audio,
}

impl DebuggerPreset {
    /// Every preset, in the order the header and the palette list them.
    pub const ALL: [Self; 3] = [Self::Debug, Self::Graphics, Self::Audio];

    /// The catalogue message that names the preset (`locales/en-US/shell.ftl`).
    #[must_use]
    pub const fn message_id(self) -> &'static str {
        match self {
            Self::Debug => "shell-debugger-preset-debug",
            Self::Graphics => "shell-debugger-preset-graphics",
            Self::Audio => "shell-debugger-preset-audio",
        }
    }

    /// The catalogue message that says what the preset shows.
    #[must_use]
    pub const fn description_id(self) -> &'static str {
        match self {
            Self::Debug => "shell-debugger-preset-debug-description",
            Self::Graphics => "shell-debugger-preset-graphics-description",
            Self::Audio => "shell-debugger-preset-audio-description",
        }
    }

    /// The preset's name in the interface language.
    #[must_use]
    pub fn label(self) -> String {
        t!(self.message_id())
    }

    /// What the preset shows, in the interface language.
    #[must_use]
    pub fn description(self) -> String {
        t!(self.description_id())
    }
}

/// The answers of the last stop, read when the machine is told to leave it.
#[derive(Default)]
struct Snapshot {
    registers: HashMap<(SourceId, &'static str), u64>,
    memory: memory::Bytes,
}

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Window visibility, command entry and focus are independent.
pub struct Debugger {
    pub keys: Keys,
    pub symbol_diagnostics: Vec<String>,
    cpu: usize,
    /// The memory view's address as typed, per CPU.
    memory: Vec<String>,
    storage: Option<AddressSpace>,
    memory_windows: memory::Windows,
    tools: tools::Tools,
    jag_input: String,
    jag_export: bool,
    pce_print_input: String,
    pce_print_invalid: bool,
    console_open: bool,
    source: source::Pane,
    symbols: symbols::Browser,
    watch: WatchEditor,
    /// Available width of the memory column, measured in monospace cells.
    memory_width: Option<f32>,
    breakpoint: String,
    conditional: RuleEditor,
    /// The pending command came from the entry field, which clears if it is admitted.
    entered: bool,
    rule_focus: ListFocus<RuleId>,
    pce_listing_address: String,
    listing_focus: ListFocus<u32>,
    listing_at: Option<(SourceId, u32)>,
    log: VecDeque<String>,
    running: bool,
    focus_step: bool,
    /// The beam position typed for a run to beam, on a raster machine.
    beam_line: u16,
    beam_clock: u16,
    error: Option<String>,
    last_stop: Snapshot,
    /// The cut of the pause the log last recorded. A pause is answered
    /// twice, by the command's reply and by the stop the run reports, in
    /// any order and possibly after a continue, and writes one line (reference 334).
    /// Another kind of stop clears it; a pause with no progress since the
    /// last one adds nothing to the log.
    paused_at: Option<Time>,
}

struct WatchEditor {
    end: String,
    value: String,
    action: top_host_api::RuleAction,
    address: String,
    port: bool,
    kind: top_host_api::AccessKind,
    phase: top_host_api::AccessPhase,
    native: watch::NativeFilters,
}

impl Default for WatchEditor {
    fn default() -> Self {
        Self {
            end: String::new(),
            value: String::new(),
            action: top_host_api::RuleAction::Stop,
            address: String::new(),
            port: false,
            kind: top_host_api::AccessKind::Write,
            phase: top_host_api::AccessPhase::Post,
            native: watch::NativeFilters::default(),
        }
    }
}

impl WatchEditor {
    fn md_rule(&self, cpu: &DebugCpu, lanes: u8) -> Option<Rule> {
        use top_host_api::{AccessKind, AccessPhase, AccessSpace};
        let start = parse_address(&self.address)?;
        let end = if self.end.trim().is_empty() {
            start
        } else {
            parse_address(&self.end)?
        };
        let execute = self.kind == AccessKind::Execute;
        let value = if execute || self.value.trim().is_empty() {
            None
        } else {
            Some(parse_address(&self.value)?)
        };
        Some(Rule {
            source: cpu.source,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(cpu.space),
                addresses: start..=end,
                kind: self.kind,
                lanes: if execute { 0 } else { lanes },
                phase: AccessPhase::Post,
                value,
                status: None,
                action: self.action,
            },
        })
    }

    fn show_md(
        &mut self,
        ui: &mut Ui,
        cpu: &DebugCpu,
        ram: &std::ops::RangeInclusive<u64>,
        lanes: u8,
        is_md: bool,
    ) -> Option<Command> {
        use top_host_api::{AccessKind, RuleAction};
        ui.horizontal_wrapped(|ui| {
            ui.label("Watch");
            ui.selectable_value(&mut self.kind, AccessKind::Read, "Read");
            ui.selectable_value(&mut self.kind, AccessKind::Write, "Write");
            ui.selectable_value(&mut self.kind, AccessKind::Execute, "Execute");
            if self.kind != AccessKind::Execute {
                ui.separator();
                ui.selectable_value(&mut self.port, false, "RAM");
                ui.selectable_value(&mut self.port, true, "Port");
            }
        });
        if self.kind == AccessKind::Execute {
            ui.weak("Match the PC at instruction start.");
        } else if self.port {
            if is_md {
                ui.weak(if lanes == 3 {
                    "VDP $C00000–$C0001F, I/O $A10000–$A1001F, BUSREQ $A11100, RESET $A11200."
                } else {
                    "YM2612 $4000–$4003, PSG $7F11, bank $6000."
                });
            } else {
                ui.weak(format!("{} port range (hex, inclusive).", cpu.name));
            }
            ui.weak("Add one rule per mirror.");
        } else {
            ui.weak(format!(
                "{} RAM · ${:X}–${:X} (hex, inclusive)",
                cpu.name,
                ram.start(),
                ram.end()
            ));
        }
        ui.horizontal_wrapped(|ui| {
            let mut enter = false;
            let mut fields = [
                ("Address", &mut self.address, "$address"),
                ("Through", &mut self.end, "Optional"),
                ("Value", &mut self.value, "Any"),
            ];
            let count = if self.kind == AccessKind::Execute {
                2
            } else {
                3
            };
            for (name, input, hint) in &mut fields[..count] {
                let label = ui.label(*name);
                let id = ui.scope_id().with(("MD watch", *name));
                let submit =
                    ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.key_pressed(Key::Enter));
                let edit = ui
                    .add(
                        TextEdit::singleline(*input)
                            .id(id)
                            .hint_text(*hint)
                            .desired_width(80.),
                    )
                    .labelled_by(label.id);
                if submit {
                    edit.request_focus();
                    enter = true;
                }
            }
            ui.selectable_value(&mut self.action, RuleAction::Stop, "Stop");
            ui.selectable_value(&mut self.action, RuleAction::Mark, "Mark");
            let rule = self.md_rule(cpu, lanes).filter(|rule| {
                let RuleSelector::Access {
                    addresses, kind, ..
                } = &rule.selector
                else {
                    unreachable!("watch editor produces an access rule");
                };
                if *kind == AccessKind::Execute {
                    !addresses.is_empty() && *addresses.end() <= last_address(cpu)
                } else if self.port {
                    // The session validates the port window, including mirrors.
                    !addresses.is_empty() && !ram.contains(addresses.start())
                } else {
                    !addresses.is_empty()
                        && ram.contains(addresses.start())
                        && ram.contains(addresses.end())
                }
            });
            let add = ui.add_enabled(rule.is_some(), Button::new("Add watchpoint"));
            if add.clicked() || enter {
                return rule.map(Command::SetRule);
            }
            None
        })
        .inner
    }

    fn show(&mut self, ui: &mut Ui, cpu: &DebugCpu, ports: AddressSpace) -> Option<Command> {
        use top_host_api::{AccessKind, AccessPhase, AccessSpace};
        if self.kind == AccessKind::Execute {
            self.kind = AccessKind::Write;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Watch");
            ui.selectable_value(&mut self.port, false, "Memory");
            ui.selectable_value(&mut self.port, true, "I/O port");
            let label = ui.label("Address");
            ui.add(
                TextEdit::singleline(&mut self.address)
                    .hint_text("$address")
                    .desired_width(80.),
            )
            .labelled_by(label.id);
            ui.selectable_value(&mut self.kind, AccessKind::Read, "Read");
            ui.selectable_value(&mut self.kind, AccessKind::Write, "Write");
            ui.selectable_value(&mut self.phase, AccessPhase::Pre, "Before");
            ui.selectable_value(&mut self.phase, AccessPhase::Post, "After");
            let address = parse_address(&self.address)
                .filter(|&addr| addr <= if self.port { 0xff } else { last_address(cpu) });
            if ui
                .add_enabled(address.is_some(), Button::new("Add watchpoint"))
                .clicked()
                && let Some(address) = address
            {
                Some(Command::SetRule(Rule {
                    source: cpu.source,
                    selector: RuleSelector::Access {
                        space: AccessSpace::Architectural(if self.port {
                            ports
                        } else {
                            cpu.space
                        }),
                        addresses: address..=address,
                        kind: self.kind,
                        lanes: 1,
                        action: top_host_api::RuleAction::Stop,
                        phase: self.phase,
                        value: None,
                        status: None,
                    },
                }))
            } else {
                None
            }
        })
        .inner
    }
}

#[derive(Default)]
struct RuleEditor {
    kind: u16,
    pc: String,
    condition: String,
    action: top_host_api::RuleAction,
    every: u32,
    once: bool,
}
impl RuleEditor {
    fn show(&mut self, ui: &mut Ui, cpu: &DebugCpu, md_events: bool) -> Option<Command> {
        use top_host_api::{
            ANY_EVENT_SOURCE, RuleAction, RuleOptions, RuleTrigger,
            observe::{
                KIND_HANDLER_ENTRY, KIND_IRQ_ACCEPT, KIND_IRQ_ACK, KIND_IRQ_LINE, KIND_IRQ_PENDING,
                KIND_LINE_START, KIND_PSG_PORT, KIND_VBLANK_START, KIND_VDP_CONTROL, KIND_VDP_DATA,
                KIND_YM_PORT, KIND_Z80_BUS_GRANT, KIND_Z80_BUS_REQUEST,
            },
        };
        const EVENTS: [(u16, &str); 14] = [
            (0, "Instruction PC"),
            (KIND_VDP_DATA, "VDP data write"),
            (KIND_VDP_CONTROL, "VDP control write"),
            (KIND_YM_PORT, "YM port write"),
            (KIND_PSG_PORT, "PSG port write"),
            (KIND_IRQ_PENDING, "IRQ pending"),
            (KIND_IRQ_LINE, "IRQ line"),
            (KIND_IRQ_ACK, "IRQ acknowledge"),
            (KIND_IRQ_ACCEPT, "IRQ acceptance"),
            (KIND_HANDLER_ENTRY, "Handler entry"),
            (KIND_LINE_START, "Line start"),
            (KIND_VBLANK_START, "VBlank start"),
            (KIND_Z80_BUS_REQUEST, "Z80 bus request"),
            (KIND_Z80_BUS_GRANT, "Z80 bus grant"),
        ];
        let available = if md_events { &EVENTS[..] } else { &EVENTS[..1] };
        if !available.iter().any(|(k, _)| *k == self.kind) {
            self.kind = 0;
        }
        let mut command = None;
        egui::CollapsingHeader::new("Conditional rule")
            .id_salt("conditional rule")
            .show(ui, |ui| {
                let label = available
                    .iter()
                    .find(|(k, _)| *k == self.kind)
                    .map_or("Instruction PC", |(_, name)| *name);
                if available.len() > 1 {
                    egui::ComboBox::new("rule trigger", "Trigger")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for &(id, name) in available {
                                ui.selectable_value(&mut self.kind, id, name);
                            }
                        });
                }
                let trigger = if self.kind == 0 {
                    ui.horizontal(|ui| {
                        let label = ui.label(format!("{} address", cpu.name));
                        ui.text_edit_singleline(&mut self.pc).labelled_by(label.id);
                    });
                    parse_address(&self.pc)
                        .and_then(|v| u32::try_from(v).ok())
                        .map(RuleTrigger::Pc)
                } else {
                    Some(RuleTrigger::Event {
                        kind: self.kind,
                        claim: None,
                    })
                };
                ui.horizontal(|ui| {
                    let label = ui.label("Condition");
                    ui.add(TextEdit::singleline(&mut self.condition).hint_text("Optional"))
                        .labelled_by(label.id);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.action, RuleAction::Stop, "Stop");
                    ui.selectable_value(&mut self.action, RuleAction::Mark, "Mark");
                    let label = ui.label("Every Nth match");
                    self.every = self.every.max(1);
                    ui.add(egui::DragValue::new(&mut self.every).range(1..=u32::MAX))
                        .labelled_by(label.id);
                    ui.checkbox(&mut self.once, "Once");
                    if ui
                        .add_enabled(trigger.is_some(), Button::new("Add rule"))
                        .clicked()
                        && let Some(trigger) = trigger
                    {
                        let condition = self.condition.trim();
                        command = Some(Command::SetRule(Rule {
                            source: if self.kind == 0 {
                                cpu.source
                            } else {
                                ANY_EVENT_SOURCE
                            },
                            selector: RuleSelector::Conditional {
                                trigger,
                                options: RuleOptions {
                                    condition: (!condition.is_empty()).then(|| condition.into()),
                                    action: self.action,
                                    every: std::num::NonZeroU32::new(self.every)
                                        .filter(|n| n.get() > 1),
                                    once: self.once,
                                },
                            },
                        }));
                    }
                });
            });
        command
    }
}
impl Debugger {
    #[must_use]
    pub fn selected_cpu(&self, probe: &dyn Probe) -> Option<SourceId> {
        probe.cpus().get(self.cpu).map(|cpu| cpu.source)
    }

    #[must_use]
    pub const fn running(&self) -> bool {
        self.running
    }

    /// The caller runs one paced frame at a time while `running()` is true.
    /// # Errors
    /// The session's admission error, also displayed beside the controls.
    pub fn dispatch(&mut self, probe: &mut dyn Probe, cmd: &Command) -> Result<(), DebugError> {
        let result = match cmd {
            Command::Workspace(action) if self.running && action.requires_pause() => {
                Err(DebugError::Unavailable)
            }
            Command::Workspace(action) => action.clone().apply(probe).map(|()| None),
            Command::StartGdb { .. } | Command::StopGdb => Err(DebugError::Unsupported),
            Command::TrackLastWriter(enabled) => {
                probe.set_last_writer_tracking(*enabled).map(|()| None)
            }
            Command::SetKDebugConsole(enabled) => probe.set_kdebug_console(*enabled).map(|()| None),
            Command::ClearKDebugConsole => probe.clear_kdebug_console().map(|()| None),
            Command::BreakAtLabel(name) => probe.break_at_label(name).map(|_| None),
            Command::SetRule(rule) => probe.set_rule(rule.clone()).map(|_| None),
            Command::ReplaceRule(id, rule) => probe.replace_rule(*id, rule.clone()).map(|_| None),
            Command::Clear(id) => probe.clear_rule(*id).map(|()| None),
            Command::Continue
            | Command::SavePng { .. }
            | Command::SaveJagFiles(_)
            | Command::SaveVgm { .. }
            | Command::SaveSnesAudio { .. } => Ok(None),
            Command::Pause => probe.pause().map(Some),
            Command::Step(unit) => probe.step(*unit).map(|_| None),
        };
        self.command_result(probe, cmd, result);
        result.map(|_| ())
    }

    /// Report a host failure that has no corresponding probe error.
    pub fn command_failed(&mut self, message: String) {
        self.entered = false;
        self.error = Some(message);
    }

    /// The runtime admitted or refused the command. A pause reply carries its cut.
    pub fn command_result(
        &mut self,
        view: &dyn Probe,
        command: &Command,
        result: Result<Option<Time>, DebugError>,
    ) {
        let entered = std::mem::take(&mut self.entered);
        match (&result, command) {
            (
                Ok(_),
                Command::Workspace(top_host_api::WorkspaceCommand::Family(
                    top_host_api::FamilyCommand::Jag(top_host_api::JagCommand::SkunkboardLine(
                        line,
                    )),
                )),
            ) if self.jag_input == *line => self.jag_input.clear(),
            (Ok(_), Command::Continue | Command::Step(_)) => self.leave_stop(view),
            (Ok(Some(cut)), Command::Pause) => {
                self.running = false;
                self.focus_step = true;
                self.record_pause(view, *cut);
            }
            _ => {}
        }
        if result.is_ok() && entered {
            self.breakpoint.clear();
        }
        if result.is_ok()
            && let Command::SetRule(Rule {
                source,
                selector: RuleSelector::Access { .. },
            }) = command
            && view.ram_write_watch(*source).is_some()
        {
            self.watch.address.clear();
            self.watch.end.clear();
            self.watch.value.clear();
        }
        self.error = result.err().map(|error| explain(command, error));
    }

    #[must_use]
    pub fn view_request(&self) -> ViewRequest {
        self.request_view(true)
    }

    #[must_use]
    pub fn memory_view_request(&self) -> ViewRequest {
        self.request_view(false)
    }

    fn request_view(&self, cpus: bool) -> ViewRequest {
        ViewRequest {
            tools: cpus.then(|| self.tools.request()),
            memory: if cpus {
                self.memory.clone()
            } else {
                Vec::new()
            },
            storage: self.storage,
            interleaved_source: self
                .tools
                .source_interleaved()
                .unwrap_or(self.source.interleaved),
            cpus,
            listing_at: self.listing_at,
            vdp: None,
            windows: self.memory_windows.requests(),
            console: if self.console_open && self.jag_export {
                view::ConsoleRequest::TextAndJagFiles
            } else {
                view::ConsoleRequest::Text
            },
            watches: self.tools.watched_bytes(cpus),
        }
    }

    pub fn set_symbols(&mut self, symbols: &top_probe::symbols::Symbols) {
        self.symbols = symbols::Browser::new(symbols);
    }

    /// Labels from a Pocket program's `game.map` / `game.sym` sidecars.
    pub fn set_ngp_symbols(&mut self, symbols: &top_probe::ngp::NgpSymbols) {
        self.symbols = symbols::Browser::pocket(symbols);
    }

    /// Labels from the PC Engine program's sidecars.
    pub fn set_pce_symbols(&mut self, symbols: &top_probe::symbols::pce::PceSymbols) {
        self.clear_symbols();
        self.symbols = symbols::Browser::pce(symbols);
    }

    /// Populate the symbol browser from Atari 5200 sidecars.
    pub fn set_a5200_symbols(&mut self, symbols: &top_probe::a5200::A5200Symbols) {
        self.symbols = symbols::Browser::a5200(symbols);
    }

    /// Populate the symbol browser from GBA sidecars.
    pub fn set_gba_symbols(&mut self, symbols: &top_probe::symbols::gba::GbaSymbols) {
        self.symbols = symbols::Browser::gba(symbols);
    }

    /// Names from a PC-FX program's sidecars, for the CPU at `source`.
    pub fn set_v810_symbols(
        &mut self,
        source: top_host_api::SourceId,
        symbols: &top_probe::symbols::v810::V810Symbols,
    ) {
        self.symbols = symbols::Browser::v810(source.0, symbols);
    }

    /// Show the RAM watch list that was kept for this game, in the text form
    /// of [`Self::changed_watch_list`].
    pub fn restore_watch_list(&mut self, text: String) {
        self.tools.restore_watch_list(text);
    }

    /// The RAM watch list as text, if it changed since it was restored.
    #[must_use]
    pub fn changed_watch_list(&self) -> Option<String> {
        self.tools.changed_watch_list()
    }

    /// Whether the RAM watch list stays on screen beside the picture.
    #[must_use]
    pub fn watch_overlay_open(&self) -> bool {
        self.tools.watch_overlay_open()
    }

    pub fn close_watch_overlay(&mut self) {
        self.tools.close_watch_overlay();
    }

    /// Draw the RAM watch list in a small window, if the user asked for it.
    pub fn show_watch_overlay(&mut self, ui: &Ui, view: &View) {
        self.tools.show_watch_overlay(ui, view);
    }

    pub fn clear_symbols(&mut self) {
        self.jag_input.clear();
        self.jag_export = false;
        self.pce_print_input.clear();
        self.pce_print_invalid = false;
        self.symbols = symbols::Browser::default();
        self.symbol_diagnostics.clear();
    }

    /// Arrange the workspace for a preset (UX-A6). Without the session's
    /// panel list yet, the preset waits for the next captured view.
    pub fn apply_preset(&mut self, preset: DebuggerPreset) {
        if preset == DebuggerPreset::Debug {
            self.follow_pc();
        }
        self.tools.apply_preset(preset);
    }

    /// The preset the workspace is arranged for, until a panel is chosen by
    /// hand.
    #[must_use]
    pub const fn preset(&self) -> Option<DebuggerPreset> {
        self.tools.preset()
    }

    /// The presets row the shell draws above the workspace: Debug, Graphics
    /// and Audio, as one radio group. Returns the preset chosen this pass,
    /// already applied.
    pub fn show_presets(&mut self, ui: &mut Ui) -> Option<DebuggerPreset> {
        let active = self.preset();
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            let layout = t!("shell-debugger-layout");
            ui.label(crate::design::text::help(layout.clone()));
            ui.scope(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(Role::RadioGroup);
                    n.set_label(layout);
                });
                for preset in DebuggerPreset::ALL {
                    let button = ui
                        .selectable_label(active == Some(preset), preset.label())
                        .on_hover_text(preset.description());
                    ui.ctx().accesskit_node_builder(button.id, |n| {
                        n.set_role(Role::RadioButton);
                        n.set_description(preset.description());
                    });
                    if button.clicked() {
                        chosen = Some(preset);
                    }
                }
            });
        });
        if let Some(preset) = chosen {
            self.apply_preset(preset);
        }
        chosen
    }

    pub fn open_memory_window(&mut self) {
        self.memory_windows.open();
    }

    pub fn close_memory_windows(&mut self) {
        self.memory_windows.close_all();
    }

    #[must_use]
    pub fn memory_windows_open(&self) -> bool {
        self.memory_windows.any_open()
    }

    pub fn show_memory_windows(&mut self, ui: &mut Ui, view: &View) -> bool {
        let before = (!self.running).then_some(&self.last_stop.memory);
        if let Some((source, pc)) = self.memory_windows.show(ui, view, before)
            && let Some(cpu) = view.cpus().iter().position(|cpu| cpu.source == source)
        {
            self.cpu = cpu;
            self.listing_at = Some((source, pc));
            self.listing_focus.request(pc);
            return true;
        }
        false
    }

    pub fn set_running(&mut self, running: bool) {
        self.running = running;
    }

    /// Call for every completed run, before painting the next pass.
    pub fn observe(&mut self, probe: &dyn Probe, outcome: &RunOutcome) {
        if let RunOutcome::Stopped(stop) = outcome {
            self.follow_pc();
            self.running = false;
            self.focus_step = true;
            if let Some(selected) = stop
                .stops
                .iter()
                .find_map(|hit| probe.cpus().iter().position(|cpu| cpu.source == hit.source))
            {
                self.cpu = selected;
            }
            self.record_stop(probe, stop);
        }
    }

    fn leave_stop(&mut self, probe: &dyn Probe) {
        let mut seen = Snapshot::default();
        for (i, cpu) in probe.cpus().iter().enumerate() {
            for r in probe.registers(cpu.source).unwrap_or_default() {
                seen.registers.insert((cpu.source, r.name), r.value);
            }
            let start = self
                .memory
                .get(i)
                .map_or(Some(u64::from(cpu.ram_start)), |text| parse_address(text));
            let region = memory_bounds(probe, cpu, self.storage);
            let Some(start) = start else {
                continue;
            };
            let size = MEMORY_ROWS
                * bytes_per_row(self.memory_width.unwrap_or(f32::INFINITY), region.digits);
            region.sample(probe, start, size, &mut seen.memory);
        }
        self.memory_windows.sample(probe, &mut seen.memory);
        self.last_stop = seen;
        self.running = true;
        // `paused_at` survives a continue: the desktop can observe a pause's
        // stop after the continue that followed it was admitted (reference 337).
    }

    fn record_pause(&mut self, probe: &dyn Probe, cut: Time) {
        if self.paused_at.replace(cut) != Some(cut) {
            self.record(format!("{}  Paused", stamp(probe, cut, cut)));
        }
    }

    fn record(&mut self, line: String) {
        if self.log.len() == LOG_LINES {
            self.log.pop_back();
        }
        self.log.push_front(line);
    }

    fn record_stop(&mut self, probe: &dyn Probe, stop: &StopReason) {
        // The log reads newest first, and one stop keeps the session's order.
        for fault in stop.device_errors.iter().rev() {
            let details: Vec<_> = fault
                .diagnostics
                .iter()
                .map(|d| match d {
                    Diagnostic::Media {
                        frame,
                        container,
                        path,
                        reason,
                    } => format!("Media frame {frame} ({container}, {path}): {reason}"),
                    Diagnostic::Evidence(path) => (*path).to_owned(),
                    Diagnostic::FloatMode => "wrong floating-point mode".to_owned(),
                    Diagnostic::Address(a) => format!("address ${a:X}"),
                    Diagnostic::Value(v) => format!("value ${v:X}"),
                    Diagnostic::Time(t) => format!("at tick {}", t.edge),
                })
                .collect();
            self.record(format!(
                "{}  {:<4} {:<13}  {} code {}  {}",
                stamp(probe, stop.cut, stop.cut),
                "",
                "Device fault",
                source_name(probe, fault.source),
                fault.code,
                details.join("  ")
            ));
        }
        for hit in stop.stops.iter().rev() {
            if hit.detail == StopDetail::KDebugHalt {
                self.record(format!(
                    "{}  KDebug_Halt  {}  cut {}",
                    stamp(probe, hit.at, stop.cut),
                    source_name(probe, hit.source),
                    stop.cut.edge,
                ));
                continue;
            }
            self.record(format!(
                "{}  #{:<3} {:<13}  {}{}",
                stamp(probe, hit.at, stop.cut),
                hit.rule_id,
                reason(hit),
                if let StopDetail::Access { kind, .. } = hit.detail
                    && hit.at != stop.cut
                {
                    let edge = if kind == top_host_api::AccessKind::Execute {
                        "start"
                    } else {
                        "effect"
                    };
                    format!(
                        "{edge} {}  cut {}  {}",
                        hit.at.edge,
                        stop.cut.edge,
                        place(probe, hit)
                    )
                } else if matches!(hit.detail, StopDetail::Event { .. }) {
                    format!("{}  cut {}", place(probe, hit), stop.cut.edge)
                } else {
                    place(probe, hit)
                },
                activity(hit)
            ));
        }
        if stop.stops.is_empty() && stop.device_errors.is_empty() {
            self.record_pause(probe, stop.cut);
        } else {
            self.paused_at = None;
        }
    }

    /// Paint through the bridge. Return a control gesture once, to the session driver.
    pub fn show(&mut self, ui: &mut Ui, probe: &dyn Probe) -> Option<Command> {
        for diagnostic in &self.symbol_diagnostics {
            ui.label(diagnostic);
        }
        let cpus = probe.cpus();
        if cpus.is_empty() {
            ui.label("This machine has no processor.");
            let signals = probe.odyssey_ext()?.odyssey_signals().ok()?;
            let command = self.signal_controls(ui);
            tools::odyssey::show(ui, &signals);
            return command;
        }
        self.cpu = self.cpu.min(cpus.len() - 1);
        self.memory.truncate(cpus.len());
        for cpu in &cpus[self.memory.len()..] {
            self.memory
                .push(format!("{:0w$X}", cpu.ram_start, w = cpu.address_digits));
        }
        let rules = probe.rules();
        let mut cmd = self.controls(ui, probe, cpus);
        let cpu = &cpus[self.cpu];
        if self.tools.select(ui) {
            ui.separator();
            let action = ScrollArea::vertical()
                .id_salt("debug tools")
                .auto_shrink(false)
                .show(ui, |ui| self.tools.show(ui, probe, cpu, self.running))
                .inner;
            if let Some((source, pc)) = self.tools.take_jump(cpu.source)
                && let Some(index) = cpus.iter().position(|cpu| cpu.source == source)
            {
                self.cpu = index;
                self.listing_at = Some((source, pc));
                self.listing_focus.request(pc);
            }
            return cmd.or(action);
        }
        // Asked once per pass: the location line, the listing's first row
        // and the marker on it are one answer.
        let current = probe.location(cpu.source).ok();
        let source = probe.source_view(
            cpu.source,
            current.as_ref().map(|location| location.pc),
            self.source.interleaved,
        );
        ui.separator();
        ScrollArea::vertical()
            .id_salt("debug workspace")
            .auto_shrink(false)
            .show(ui, |ui| {
                if let Some(source) = &source {
                    let action = self.source.show(ui, cpu, current.as_ref(), source, &rules);
                    cmd = cmd.take().or(action);
                    ui.separator();
                }
                match self.symbols.show(ui, cpu) {
                    Some(symbols::Action::Listing(pc)) => {
                        self.listing_at = Some((cpu.source, pc));
                        self.listing_focus.request(pc);
                    }
                    Some(symbols::Action::Breakpoint(pc)) => {
                        cmd = cmd.take().or(Some(Command::SetRule(Rule {
                            source: cpu.source,
                            selector: RuleSelector::Instruction { pc },
                        })));
                    }
                    Some(symbols::Action::BreakAtLabel(name)) => {
                        cmd = cmd.take().or(Some(Command::BreakAtLabel(name)));
                    }
                    Some(symbols::Action::Memory(space, address)) => {
                        self.memory_windows.open_at(space, u64::from(address));
                    }
                    None => {}
                }
                let glyph = glyph_width(ui);
                let left = |this: &mut Self, ui: &mut Ui| {
                    this.cpu_panel(ui, probe, cpu, current.as_ref());
                    this.memory_panel(ui, probe, cpu, glyph);
                    this.call_history(ui, probe, cpu);
                };
                let right = |this: &mut Self, ui: &mut Ui| {
                    let a = this.listing(ui, probe, cpu, current.as_ref(), &rules);
                    let b = this.breakpoints(ui, probe, cpu, &rules, source.is_some());
                    a.or(b)
                };
                // Two columns when the wider one fits: 73 cells of memory.
                let action = if ui.available_width() >= 2. * 75. * glyph {
                    ui.columns(2, |cols| {
                        left(self, &mut cols[0]);
                        right(self, &mut cols[1])
                    })
                } else {
                    left(self, ui);
                    right(self, ui)
                };
                cmd = cmd.take().or(action);
                ui.separator();
                self.stop_log(ui);
            });
        cmd
    }

    /// Run and step a machine that has no processor.
    fn signal_controls(&self, ui: &mut Ui) -> Option<Command> {
        let stopped = !self.running;
        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            let run = if stopped {
                ("Continue", Command::Continue)
            } else {
                ("Pause", Command::Pause)
            };
            if ui.button(run.0).clicked() {
                command = Some(run.1);
            }
            for (label, unit) in [
                ("Step line", StepUnit::Line),
                ("Step field", StepUnit::Field),
            ] {
                if ui.add_enabled(stopped, Button::new(label)).clicked() {
                    command = Some(Command::Step(unit));
                }
            }
        });
        command
    }

    #[allow(clippy::too_many_lines)] // The run, step and beam controls share one row of buttons.
    fn controls(&mut self, ui: &mut Ui, probe: &dyn Probe, cpus: &[DebugCpu]) -> Option<Command> {
        let mut cmd = None;
        let stopped = !self.running;
        let run = if stopped {
            Command::Continue
        } else {
            Command::Pause
        };
        let step = |cpu: usize| {
            Command::Step(StepUnit::Instruction {
                master: cpus[cpu].source,
            })
        };
        let accepts_keys = !ui.ctx().text_edit_focused()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.memory(|memory| memory.is_above_modal_layer(ui.layer_id()));
        let master = cpus[self.cpu].source;
        let beam = probe.beam();
        let navigation = probe.supports_navigation(master) || beam.is_some();
        let keys = [
            self.keys.run,
            self.keys.step,
            self.keys.over,
            self.keys.out,
            self.keys.run_to,
        ];
        let pressed = accepts_keys
            .then(|| Self::pressed_key(ui, &keys[..if navigation { 5 } else { 2 }]))
            .flatten();
        let run_key = pressed == Some(0);
        let step_key = pressed == Some(1);
        if run_key {
            cmd = Some(run.clone());
        } else if step_key && stopped {
            cmd = Some(step(self.cpu));
        }
        ui.horizontal_wrapped(|ui| {
            let label = if stopped { "Continue" } else { "Pause" };
            if key_button(ui, true, label, self.keys.run).clicked() {
                cmd = Some(run);
            }
            // Focus asked for before the button is laid out shows its ring
            // in this pass. Asked for afterwards, it shows in the next one.
            let focus = accepts_keys && std::mem::take(&mut self.focus_step);
            let id = ui.next_auto_id();
            if focus {
                ui.memory_mut(|m| m.request_focus(id));
            }
            let button = key_button(ui, stopped, "Step", self.keys.step);
            if focus && button.id != id {
                button.request_focus();
            }
            if button.clicked() {
                cmd = Some(step(self.cpu));
            }
            if probe.steps_branch_delay_slot(master)
                && ui
                    .add_enabled(stopped, Button::new(t!("shell-debugger-step-delay-slot")))
                    .clicked()
            {
                cmd = Some(Command::Step(StepUnit::BranchAndDelaySlot { master }));
            }
            if navigation {
                cmd = cmd.take().or(self.navigation_buttons(ui, master, pressed));
            }
            if probe.steps_fields() && ui.add_enabled(stopped, Button::new("Step field")).clicked()
            {
                cmd = Some(Command::Step(StepUnit::Field));
            }
            if let Some(mut iterations) = probe
                .ngp_ext()
                .and_then(top_host_api::NgpProbeExt::ngp_iterations)
                && ui
                    .checkbox(&mut iterations, "Each repeat")
                    .on_hover_text(
                        "Report every element of a block repeat. Off, a repeat is one instruction.",
                    )
                    .changed()
            {
                cmd = Some(Command::Workspace(top_host_api::WorkspaceCommand::Family(
                    top_host_api::FamilyCommand::Ngp(top_host_api::NgpCommand::Iterations(
                        iterations,
                    )),
                )));
            }
            let pce = cpus[self.cpu].name == top_host_api::PCE_CPU_NAME;
            let source_pc = pce
                .then(|| probe.location(master).ok().map(|location| location.pc))
                .flatten();
            if pce {
                if probe.source_view(master, source_pc, false).is_some()
                    && ui
                        .add_enabled(stopped, Button::new(t!("shell-debugger-pce-step-source")))
                        .on_hover_text(t!("shell-debugger-pce-step-source-help"))
                        .clicked()
                {
                    cmd = Some(Command::Step(StepUnit::Source { master }));
                }
            } else if (beam.is_some() || a7800_source::is_sally(&cpus[self.cpu]))
                && probe.source_view(master, None, false).is_some()
            {
                cmd = a7800_source::step(ui, stopped, master).or(cmd.take());
            }
            if let Some(beam) = beam {
                let maria = a7800_source::is_sally(&cpus[self.cpu]);
                cmd = cmd.take().or(self.beam_controls(ui, stopped, beam, maria));
            } else if cpus[self.cpu].name == top_host_api::PCE_CPU_NAME
                && ui.add_enabled(stopped, Button::new("Step line")).clicked()
            {
                cmd = Some(Command::Step(StepUnit::Line));
            }
            ui.separator();
            ui.scope(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(Role::RadioGroup);
                    n.set_label("CPU");
                });
                for (i, c) in cpus.iter().enumerate() {
                    let tab = ui.selectable_label(i == self.cpu, c.name);
                    ui.ctx()
                        .accesskit_node_builder(tab.id, |n| n.set_role(Role::RadioButton));
                    if tab.clicked() {
                        self.cpu = i;
                        self.follow_pc();
                    }
                }
            });
            ui.separator();
            let warn = ui.visuals().warn_fg_color;
            if probe.armed() {
                ui.colored_label(warn, "DBG").on_hover_text(
                    "A breakpoint, step, or KDebug halt is armed. The machine runs slower.",
                );
            }
            if probe.field_info().is_some_and(|field| !field.complete) {
                ui.colored_label(warn, "Partial frame").on_hover_text(
                    "The machine stopped inside a field. The picture ends at the stop.",
                );
            }
            if let Some(mut tracking) = probe.last_writer_tracking()
                && ui.checkbox(&mut tracking, "Track last writer").changed()
            {
                cmd = Some(Command::TrackLastWriter(tracking));
            }
            let console = if pce {
                t!("shell-debugger-pce-console")
            } else if console::is_jag(cpus) {
                t!("debug-jag-console")
            } else {
                "KDebug console".into()
            };
            if probe.kdebug_console().is_some() && ui.button(console).clicked() {
                self.console_open = true;
            }
            if let Some(error) = &self.error {
                let said = ui.colored_label(ui.visuals().error_fg_color, error);
                // A refusal is announced without moving the focus to it.
                ui.ctx()
                    .accesskit_node_builder(said.id, |n| n.set_live(Live::Polite));
            }
        });
        cmd
    }

    /// The steps of a raster machine: to the next line, to the next WSYNC strobe
    /// and to a beam position, with the beam it stands at.
    fn beam_controls(
        &mut self,
        ui: &mut Ui,
        stopped: bool,
        beam: top_host_api::BeamPosition,
        maria: bool,
    ) -> Option<Command> {
        use top_host_api::BeamTarget;
        let mut cmd = None;
        if ui.add_enabled(stopped, Button::new("Step line")).clicked() {
            cmd = Some(Command::Step(StepUnit::Line));
        }
        if ui
            .add_enabled(stopped, Button::new("To WSYNC"))
            .on_hover_text("Run until the next write to WSYNC retires")
            .clicked()
        {
            cmd = Some(Command::Step(StepUnit::Beam(BeamTarget::Wsync)));
        }
        ui.add(egui::DragValue::new(&mut self.beam_line).range(0..=674))
            .on_hover_text("Line, counted from the start of the field");
        let last_clock = if maria { 453 } else { 227 };
        ui.add(egui::DragValue::new(&mut self.beam_clock).range(0..=last_clock))
            .on_hover_text("Colour clock, counted from the start of the line");
        if ui
            .add_enabled(stopped, Button::new("To beam"))
            .on_hover_text("Run to this line and colour clock")
            .clicked()
        {
            cmd = Some(Command::Step(StepUnit::Beam(BeamTarget::Position {
                line: self.beam_line,
                clock: self.beam_clock,
            })));
        }
        ui.label(format!(
            "Beam line {} clock {} · field {}{}",
            beam.line,
            beam.clock,
            beam.frame,
            if beam.held { " · WSYNC hold" } else { "" }
        ));
        cmd
    }

    fn navigation_buttons(
        &self,
        ui: &mut Ui,
        master: SourceId,
        pressed: Option<usize>,
    ) -> Option<Command> {
        let cursor = self.listing_focus.row().copied();
        let mut command = None;
        for (index, (label, key, unit)) in [
            ("Step over", self.keys.over, Some(StepUnit::Over { master })),
            ("Step out", self.keys.out, Some(StepUnit::Out { master })),
            (
                "Run to cursor",
                self.keys.run_to,
                cursor.map(|pc| StepUnit::RunTo { master, pc }),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let button = key_button(ui, !self.running && unit.is_some(), label, key);
            if !self.running && (button.clicked() || pressed == Some(index + 2)) {
                command = unit.map(Command::Step);
            }
        }
        command
    }

    fn pressed_key(ui: &Ui, keys: &[Option<KeyboardShortcut>]) -> Option<usize> {
        let mut pressed = None;
        ui.input_mut(|input| {
            if !input.focused {
                return;
            }
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let held = |binding: Option<KeyboardShortcut>| {
                    binding.is_some_and(|binding| {
                        *key == binding.logical_key && modifiers.matches_exact(binding.modifiers)
                    })
                };
                let Some(index) = keys.iter().copied().position(held) else {
                    return true;
                };
                if !repeat {
                    pressed.get_or_insert(index);
                }
                false
            });
        });
        pressed
    }

    fn cpu_panel(
        &self,
        ui: &mut Ui,
        probe: &dyn Probe,
        cpu: &DebugCpu,
        current: Option<&Location>,
    ) {
        heading(ui, "CPU");
        match current {
            Some(l) => {
                ui.add(Label::new(mono(ui, &location(cpu, l))).truncate());
            }
            None => {
                ui.label("No instruction address yet.");
            }
        }
        let Ok(registers) = probe.registers(cpu.source) else {
            ui.label("Registers are not available.");
            return;
        };
        let font = TextStyle::Monospace.resolve(ui.style());
        let (weak, text, warn) = colours(ui);
        // Four to a row: D0 to D7 make two rows, and so do A0 to A6 with USP.
        egui::Grid::new(("registers", cpu.source.0))
            .spacing([2. * glyph_width(ui), 2.])
            .show(ui, |ui| {
                for row in registers.chunks(4) {
                    for r in row {
                        let width = usize::from(r.bits).div_ceil(4);
                        let changed = !self.running
                            && self
                                .last_stop
                                .registers
                                .get(&(cpu.source, r.name))
                                .is_some_and(|before| *before != r.value);
                        let mut job = LayoutJob::default();
                        append(&mut job, &font, weak, &format!("{:<4} ", r.name));
                        append(
                            &mut job,
                            &font,
                            if changed { warn } else { text },
                            &format!("{:0width$X}", r.value),
                        );
                        let cell = ui.add(Label::new(job).extend());
                        if changed {
                            describe(ui, &cell, CHANGED);
                        }
                    }
                    ui.end_row();
                }
            });
        for r in &registers {
            let flags = probe.register_flags(cpu.source, r.name);
            if flags.is_empty() {
                continue;
            }
            let set: Vec<_> = flags
                .iter()
                .filter(|flag| (r.value >> flag.bit) & 1 != 0)
                .map(|flag| flag.name)
                .collect();
            let set = if set.is_empty() {
                "no flags set".to_owned()
            } else {
                set.join(" ")
            };
            ui.add(Label::new(mono(ui, &format!("{}: {set}", r.name))).truncate());
        }
    }

    fn memory_space(&mut self, ui: &mut Ui, probe: &dyn Probe, cpu: &DebugCpu) {
        let choices: Vec<_> = probe
            .address_spaces()
            .iter()
            .filter(|&&(id, _)| {
                !probe.cpus().iter().any(|c| c.space == id)
                    && probe.memory_len(id).is_some_and(|len| len != 0)
            })
            .copied()
            .collect();
        if self
            .storage
            .is_some_and(|space| !choices.iter().any(|&(id, _)| id == space))
        {
            self.storage = None;
        }
        if !choices.is_empty() {
            let previous = self.storage;
            let logical = format!("{} memory", cpu.name);
            let name = choices
                .iter()
                .find(|&&(id, _)| Some(id) == self.storage)
                .map_or(logical.as_str(), |&(_, name)| name);
            egui::ComboBox::from_id_salt("memory space")
                .selected_text(memory::memory_label(name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.storage, None, &logical);
                    for (id, name) in choices {
                        ui.selectable_value(
                            &mut self.storage,
                            Some(id),
                            memory::memory_label(name),
                        );
                    }
                });
            if previous != self.storage {
                self.memory[self.cpu] = if self.storage.is_some() {
                    "0000".into()
                } else {
                    format!("{:0width$X}", cpu.ram_start, width = cpu.address_digits)
                };
            }
        }
    }

    fn memory_panel(&mut self, ui: &mut Ui, probe: &dyn Probe, cpu: &DebugCpu, glyph: f32) {
        ui.add_space(6.);
        self.memory_space(ui, probe, cpu);
        let region = memory_bounds(probe, cpu, self.storage);
        let memory::Region { space, end, digits } = region;
        // Sixteen bytes a row where they fit, eight where they do not.
        let width = ui.available_width() / glyph;
        self.memory_width = Some(width);
        let per_row = bytes_per_row(width, digits);
        let page = MEMORY_ROWS * per_row;
        let address_id = ui.scope_id().with(("memory address", self.cpu));
        let text = &mut self.memory[self.cpu];
        let mut go = None;
        ui.horizontal(|ui| {
            heading(ui, "Memory");
            ui.label("at");
            ui.add(
                TextEdit::singleline(text)
                    .id(address_id)
                    .font(TextStyle::Monospace)
                    .desired_width(cells(digits + 2) * glyph),
            );
            // "at" reads well beside the heading and says nothing alone.
            ui.ctx()
                .accesskit_node_builder(address_id, |n| n.set_label("Memory address"));
            if let Some(start) = parse_address(text).filter(|a| *a <= end) {
                go = memory::page_navigation(ui, start, end, page);
            }
            if space == cpu.space && ui.button("RAM").clicked() {
                go = Some(u64::from(cpu.ram_start));
            }
        });
        if let Some(address) = go {
            *text = format!("{address:0digits$X}");
        }
        let Some(start) = parse_address(text).filter(|a| *a <= end) else {
            ui.label("Not a hexadecimal address in this CPU's space.");
            return;
        };
        let before = (!self.running).then_some(&self.last_stop.memory);
        region.render(ui, probe, start, per_row, memory::Group::Byte, before, None);
    }

    fn follow_pc(&mut self) {
        self.listing_at = None;
        self.listing_focus = ListFocus::default();
    }

    fn call_history(&mut self, ui: &mut Ui, probe: &dyn Probe, cpu: &DebugCpu) {
        use top_host_api::observe::StackFlow;
        let Some(history) = probe.call_history(cpu.source) else {
            return;
        };
        heading(ui, "Call history");
        if history.approximate {
            ui.weak("Approximate · stack pointer changed outside a call or return");
        }
        if history.events.is_empty() {
            ui.weak("No transfers observed");
        }
        ScrollArea::vertical()
            .id_salt(("call history", cpu.source.0))
            .max_height(150.)
            .show(ui, |ui| {
                for (event, bank) in history.events.iter().rev() {
                    let kind = match event.flow {
                        StackFlow::Call { .. } => "Call".to_owned(),
                        StackFlow::Return { .. } => "Return".to_owned(),
                        StackFlow::Interrupt => "Interrupt".to_owned(),
                        StackFlow::Exception { vector, .. } => format!("Exception {vector}"),
                        StackFlow::Ordinary => continue,
                    };
                    let pc = event.pc;
                    let mut label = format!(
                        "{kind}  ${pc:0w$X}  SP ${:0w$X}",
                        event.level.sp,
                        w = cpu.address_digits
                    );
                    if cpu.address_digits == 4 {
                        use std::fmt::Write;
                        write!(&mut label, "  bank ${bank:03X}").unwrap();
                    }
                    if ui
                        .link(label)
                        .on_hover_text("Show destination in the current mapping")
                        .clicked()
                    {
                        self.listing_at = Some((cpu.source, pc));
                        self.listing_focus.request(pc);
                    }
                }
            });
    }

    fn pce_listing_controls(&mut self, ui: &mut Ui, source: SourceId) {
        ui.horizontal(|ui| {
            let input = ui.add(
                TextEdit::singleline(&mut self.pce_listing_address)
                    .hint_text("Logical or bank:offset")
                    .desired_width(140.),
            );
            let enter = input.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if ui.button("Go to listing").clicked() || enter {
                if let Some(address) = pce_listing_address(&self.pce_listing_address) {
                    let pc = address.pc();
                    self.listing_at = Some((source, pc));
                    self.listing_focus.request(pc);
                    self.error = None;
                } else {
                    self.error =
                        Some("Enter a logical address or bank:offset in hexadecimal.".into());
                }
            }
        });
    }

    fn listing(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        cpu: &DebugCpu,
        current: Option<&Location>,
        rules: &[(RuleId, Rule)],
    ) -> Option<Command> {
        heading(ui, "Listing");
        let pce = cpu.name == top_host_api::PCE_CPU_NAME;
        if pce {
            self.pce_listing_controls(ui, cpu.source);
        }
        let mut start = current.map(|l| l.pc);
        if let Some((source, pc)) = self.listing_at
            && source == cpu.source
        {
            if ui.button("Follow PC").clicked() {
                self.follow_pc();
            } else {
                start = Some(pc);
            }
        }
        let rows = start
            .and_then(|pc| probe.listing(cpu.source, pc, LISTING_ROWS).ok())
            .unwrap_or_default();
        if rows.is_empty() {
            ui.label(if current.is_some() {
                "No listing available at this address."
            } else {
                "No listing: no instruction address yet."
            });
            return None;
        }
        let keys: Vec<_> = rows.iter().map(|r| r.pc).collect();
        if pce || probe.call_history(cpu.source).is_some() {
            self.listing_focus.keep_or_first(&keys);
            if let Some(pc) = self.listing_focus.row() {
                let address = listing_address(cpu, *pc);
                ui.weak(format!(
                    "Cursor ${address} · Right-click or use ↑ ↓ to move"
                ));
            }
        }
        let column = |f: fn(&ListingLine) -> String| rows.iter().map(|r| f(r).len()).max();
        let labels = rows
            .iter()
            .filter_map(|r| r.label.as_ref())
            .map(|l| offset_label(l).chars().count())
            .max();
        let widths = [
            labels.unwrap_or(0).min(24),
            column(|r| hex(&r.bytes)).unwrap_or(0),
        ];
        // A row is exactly this tall: the list lays its rows out by it.
        let height =
            ui.spacing().interact_size.y.max(
                ui.text_style_height(&TextStyle::Monospace) + 2. * ui.spacing().button_padding.y,
            );
        let mut cmd = None;
        let area = ScrollArea::vertical()
            .id_salt(("listing", cpu.source.0))
            .max_height(cells(LISTING_ROWS) * height);
        // Rows touch, as the lines of the memory view do.
        let spacing = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
        self.listing_focus.show(ui, area, &keys, height, |ui, pc| {
            let row = rows.iter().find(|r| r.pc == *pc).unwrap();
            let rule = rules.iter().find(|(_, r)| {
                r.source == cpu.source && r.selector == RuleSelector::Instruction { pc: row.pc }
            });
            let next = current.is_some_and(|l| l.pc == row.pc);
            let address = listing_address(cpu, row.pc);
            let (job, name) = listing_row(ui, row, widths, address, next, rule.is_some());
            let button = ui.add(
                Button::selectable(rule.is_some(), job)
                    .truncate()
                    .frame_when_inactive(false)
                    .min_size(egui::vec2(ui.available_width(), height)),
            );
            ui.ctx()
                .accesskit_node_builder(button.id, |n| n.set_label(name));
            if button.secondary_clicked() {
                button.request_focus();
            }
            if button.clicked() {
                cmd = Some(rule.map_or_else(
                    || {
                        Command::SetRule(Rule {
                            source: cpu.source,
                            selector: RuleSelector::Instruction { pc: row.pc },
                        })
                    },
                    |(id, _)| Command::Clear(*id),
                ));
            }
            // The hover text is also what a screen reader says after the name.
            let action = if rule.is_some() {
                "Remove the breakpoint"
            } else {
                "Break here"
            };
            if next {
                button.on_hover_text(format!("{NEXT}. {action}"))
            } else {
                button.on_hover_text(action)
            }
        });
        ui.spacing_mut().item_spacing.y = spacing;
        cmd
    }

    fn breakpoints(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        cpu: &DebugCpu,
        rules: &[(RuleId, Rule)],
        source_available: bool,
    ) -> Option<Command> {
        let mut cmd = None;
        ui.add_space(6.);
        ui.horizontal(|ui| {
            heading(ui, "Breakpoints");
            let label = ui.label("Break at");
            // Enter in the field, and not an Enter that follows a focus
            // moved away from it, as a stop moves it to Step.
            let id = ui.scope_id().with("break at");
            let enter = ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.key_pressed(Key::Enter));
            let field = ui
                .add(
                    TextEdit::singleline(&mut self.breakpoint)
                        .id(id)
                        .hint_text(breakpoint_hint(probe, cpu, source_available))
                        .desired_width(150.),
                )
                .labelled_by(label.id);
            if enter {
                // The field keeps the keyboard, for the next one.
                field.request_focus();
            }
            if (ui.button("Add").clicked() || enter) && !self.breakpoint.trim().is_empty() {
                let target = self.breakpoint.trim();
                if cpu.name == top_host_api::PCE_CPU_NAME {
                    self.entered = true;
                    cmd = Some(pce_breakpoint(cpu.source, target, source_available));
                    return;
                }
                let hex = target
                    .strip_prefix('$')
                    .or_else(|| target.strip_prefix("0x"))
                    .or_else(|| target.strip_prefix("0X"));
                self.entered = true;
                match hex.map(|hex| u32::from_str_radix(hex, 16)) {
                    Some(Ok(pc)) => {
                        cmd = Some(Command::SetRule(Rule {
                            source: cpu.source,
                            selector: RuleSelector::Instruction { pc },
                        }));
                    }
                    Some(Err(_)) => {
                        self.entered = false;
                        self.error = Some(format!("\"{target}\" is not a hexadecimal address."));
                    }
                    None => {
                        cmd = named_breakpoint(probe, cpu.source, target, source_available);
                    }
                }
            }
        });
        if cpu.source == top_host_api::GBA_ARM {
            cmd = self.watch.show_gba(ui, cpu).or(cmd);
        } else if let Some(ports) = probe.io_space(cpu.source) {
            if probe.supports_conditional_access(cpu.source) {
                cmd = self
                    .watch
                    .show_native(ui, cpu, ports, probe.io_address_mask(cpu.source))
                    .or(cmd);
            } else {
                cmd = self.watch.show(ui, cpu, ports).or(cmd);
                ui.weak(
                    "Watchpoints match an exact memory address or I/O port number. Add one for each mirror.",
                );
            }
            if rules.is_empty() {
                ui.weak("Enter a hexadecimal address or choose a row in the listing.");
            }
        } else {
            let is_md = probe.dma_fifo_tracking().is_some();
            if let Some((ram, lanes)) = probe.ram_write_watch(cpu.source) {
                cmd = self.watch.show_md(ui, cpu, &ram, lanes, is_md).or(cmd);
                if self.watch.kind == top_host_api::AccessKind::Read
                    && let Some(note) = probe
                        .md_ext()
                        .and_then(|md| md.md_read_watch_note(cpu.source))
                {
                    ui.label(note);
                }
            }
            if let Some(add) = self.conditional.show(ui, cpu, is_md) {
                cmd = Some(add);
            }
            if rules.is_empty() {
                ui.weak(if source_available {
                    "Type file:line or a label, or choose a row."
                } else {
                    "None. Type a label, or choose a row of the listing."
                });
            }
        }
        cmd = interrupt_breaks::show(ui, probe, cpu.source, rules).or(cmd);
        self.rule_list(ui, probe, rules, &mut cmd);
        cmd
    }

    fn rule_list(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        rules: &[(RuleId, Rule)],
        cmd: &mut Option<Command>,
    ) {
        let ids: Vec<_> = rules.iter().map(|(id, _)| *id).collect();
        let height = ui.spacing().interact_size.y;
        self.rule_focus.show(
            ui,
            ScrollArea::vertical().id_salt("rules").max_height(110.),
            &ids,
            height,
            |ui, id| {
                let (_, rule) = rules.iter().find(|(key, _)| key == id).unwrap();
                let mut what = describe_rule(probe, rule);
                if let Some(status) = probe.rule_status(*id) {
                    use std::fmt::Write as _;
                    let _ = write!(
                        what,
                        "  {} {}{}",
                        status.matches,
                        if status.matches == 1 {
                            "match"
                        } else {
                            "matches"
                        },
                        if status.disabled { " · disabled" } else { "" }
                    );
                    if let Some(top_host_api::RuleHitCategory::Unavailable { offset, reason }) =
                        status.last.map(|hit| hit.category)
                    {
                        let _ = write!(what, " · unavailable at byte {offset} ({reason})");
                    }
                }
                ui.horizontal(|ui| {
                    if probe.rule_status(*id).is_some_and(|s| s.disabled)
                        && ui.button("Re-arm").clicked()
                    {
                        *cmd = Some(Command::ReplaceRule(*id, rule.clone()));
                    }
                    let button = ui.button("Remove");
                    ui.ctx().accesskit_node_builder(button.id, |n| {
                        n.set_label(format!("Remove #{id}  {what}"));
                    });
                    ui.add(Label::new(mono(ui, &format!("#{id:<3} {what}"))).truncate());
                    if button.clicked() {
                        *cmd = Some(Command::Clear(*id));
                    }
                    button
                })
                .inner
            },
        );
        show_rule_hits(ui, probe);
    }

    fn stop_log(&self, ui: &mut Ui) {
        heading(ui, "Stop log");
        if self.log.is_empty() {
            ui.weak("Nothing yet. Each stop writes a line: when, which rule, why and where.");
        }
        let font = TextStyle::Monospace.resolve(ui.style());
        let (weak, normal, _) = colours(ui);
        for (i, line) in self.log.iter().enumerate() {
            // The newest line is the stop the panels above show.
            let colour = if i == 0 { normal } else { weak };
            let mut job = LayoutJob::default();
            append(&mut job, &font, colour, line);
            ui.add(Label::new(job).truncate());
        }
    }
}

fn show_rule_hits(ui: &mut Ui, probe: &dyn Probe) {
    let hits = probe.rule_hits();
    if !hits.is_empty() {
        egui::CollapsingHeader::new("Rule hits")
            .id_salt("rule hits")
            .show(ui, |ui| {
                for hit in hits.iter().rev() {
                    let result = match hit.category {
                        top_host_api::RuleHitCategory::Unavailable { offset, reason } => {
                            format!("Unavailable at byte {offset} ({reason})")
                        }
                        top_host_api::RuleHitCategory::Mark => "Mark".into(),
                        top_host_api::RuleHitCategory::Stop => "Stop".into(),
                    };
                    let name = source_name(probe, SourceId(u32::from(hit.source)));
                    ui.label(format!(
                        "Tick {}  {name}  #{}  {result}",
                        hit.at.edge, hit.rule_id
                    ));
                }
            });
    }
}

/// When a log line happened: field and tick, then the raster line where the
/// session names one. That line is the cut's, so an event before the cut has
/// none, and neither has a view that was captured at another cut.
fn stamp(probe: &dyn Probe, at: Time, cut: Time) -> String {
    use std::fmt::Write as _;
    let mut text = timestamp(probe, at);
    // A stop's cut is the first tick after its event.
    if cut.edge.saturating_sub(at.edge) <= 1
        && probe.field_info().is_some_and(|field| field.end == cut)
        && let Some(line) = probe
            .md_ext()
            .and_then(top_host_api::MdProbeExt::md_raster_line)
    {
        let _ = write!(text, "  line {line:<3}");
    }
    text
}

/// What the CPU had done by the stop, for the end of its log line. An access
/// rule already names its access, and every CPU is always fetching.
fn activity(hit: &DebugStop) -> String {
    use std::fmt::Write as _;
    use top_host_api::CycleKind;
    let Some(activity) = &hit.activity else {
        return String::new();
    };
    let mut text = String::new();
    if let Some(access) = activity
        .access
        .filter(|_| !matches!(hit.detail, StopDetail::Access { .. }))
    {
        let verb = match access.kind {
            CycleKind::Read | CycleKind::RmwRead => Some("read"),
            CycleKind::Write | CycleKind::RmwWrite => Some("write"),
            CycleKind::IoRead => Some("port read"),
            CycleKind::IoWrite => Some("port write"),
            CycleKind::Fetch | CycleKind::Iack | CycleKind::Pin => None,
        };
        if let Some(verb) = verb {
            let _ = write!(text, "  {verb} ${:X}", access.address);
            if access.pending {
                text += " pending";
            }
        }
    }
    for change in &activity.address_registers {
        let _ = write!(
            text,
            "  {} ${:X} to ${:X}",
            change.name, change.before, change.after
        );
    }
    if let Some(vector) = activity.exception_vector {
        let _ = write!(text, "  exception vector {vector}");
    }
    if activity.interrupt_accepted {
        text += "  interrupt accepted";
    }
    text
}

/// Field and tick, from the session's field at the stop.
fn timestamp(probe: &dyn Probe, t: Time) -> String {
    let field = probe.field_info().filter(|f| {
        f.start.domain == t.domain && f.end.domain == t.domain && f.start.edge <= t.edge
    });
    let text = match field {
        Some(f) if f.complete && f.end.edge <= t.edge => {
            format!("field {} +{}", f.index + 1, t.edge - f.end.edge)
        }
        Some(f) => format!("field {} +{}", f.index, t.edge - f.start.edge),
        None => format!("tick {}", t.edge),
    };
    format!("{text:<18}")
}

/// The painted row, and its name: the row without its marks, which are states.
fn pce_listing_address(text: &str) -> Option<top_host_api::PceCodeAddress> {
    use top_host_api::PceCodeAddress;
    let text = text.trim();
    if let Some((bank, offset)) = text.split_once(':') {
        if bank.eq_ignore_ascii_case("rom") {
            let offset = u32::try_from(top_host_api::parse_pce_hex(offset)?).ok()?;
            if offset < 0x100_0000 {
                return Some(PceCodeAddress::Rom(offset));
            }
            return None;
        }
        top_host_api::parse_pce_bank_address(text).map(PceCodeAddress::Physical)
    } else {
        u16::try_from(top_host_api::parse_pce_hex(text)?)
            .ok()
            .map(PceCodeAddress::Logical)
    }
}

fn breakpoint_hint(probe: &dyn Probe, cpu: &DebugCpu, source_available: bool) -> String {
    if cpu.name == top_host_api::PCE_CPU_NAME {
        t!("shell-debugger-pce-break-hint")
    } else if probe.io_space(cpu.source).is_some() {
        "$address".into()
    } else if source_available {
        "file:line, label or $address".into()
    } else {
        "label or $address".into()
    }
}

fn pce_breakpoint(source: SourceId, text: &str, source_available: bool) -> Command {
    if let Some(address) = pce_listing_address(text) {
        return Command::SetRule(Rule {
            source,
            selector: RuleSelector::Instruction { pc: address.pc() },
        });
    }
    source_available
        .then(|| source::parse_rule(source, text))
        .flatten()
        .unwrap_or_else(|| Command::BreakAtLabel(text.into()))
}

fn listing_address(cpu: &DebugCpu, pc: u32) -> String {
    use top_host_api::PceCodeAddress;
    if cpu.name == top_host_api::PCE_CPU_NAME {
        match PceCodeAddress::from_pc(pc) {
            Some(PceCodeAddress::Physical(address)) => return address.to_string(),
            Some(PceCodeAddress::Rom(offset)) => return format!("ROM:{offset:X}"),
            _ => {}
        }
    }
    format!("{pc:0w$X}", w = cpu.address_digits)
}

fn listing_row(
    ui: &Ui,
    row: &ListingLine,
    [labels, bytes]: [usize; 2],
    mut name: String,
    next: bool,
    armed: bool,
) -> (LayoutJob, String) {
    let font = TextStyle::Monospace.resolve(ui.style());
    let (weak, normal, warn) = colours(ui);
    let strong = ui.visuals().strong_text_color();
    let mut job = LayoutJob::default();
    let stop = ui.visuals().error_fg_color;
    append(&mut job, &font, stop, if armed { "*" } else { " " });
    append(&mut job, &font, warn, if next { "> " } else { "  " });
    append(&mut job, &font, if next { strong } else { weak }, &name);
    let label = row.label.as_ref().map_or_else(String::new, offset_label);
    let code = hex(&row.bytes);
    let target = row
        .target
        .as_ref()
        .map_or_else(String::new, |t| format!(" <{}>", offset_label(t)));
    if labels > 0 {
        let shown = if label.chars().count() > labels {
            let mut short: String = label.chars().take(labels - 1).collect();
            short.push('…');
            short
        } else {
            label.clone()
        };
        append(&mut job, &font, normal, &format!("  {shown:<labels$}"));
    }
    append(&mut job, &font, weak, &format!("  {code:<bytes$}  "));
    let text = if next { strong } else { normal };
    append(&mut job, &font, text, &row.text);
    append(&mut job, &font, weak, &target);
    for part in [&label, &code, &row.text] {
        if !part.is_empty() {
            name.push_str("  ");
            name.push_str(part);
        }
    }
    name.push_str(&target);
    (job, name)
}

/// A panel's title, which a screen reader can jump to.
fn heading(ui: &mut Ui, text: &str) {
    let title = ui.strong(text);
    ui.ctx()
        .accesskit_node_builder(title.id, |n| n.set_role(Role::Heading));
}

fn key_button(ui: &mut Ui, enabled: bool, text: &str, key: Option<KeyboardShortcut>) -> Response {
    let shortcut = key.map(|key| ui.ctx().format_shortcut(&key));
    let mut button = Button::new(text);
    if let Some(shortcut) = &shortcut {
        button = button.shortcut_text(shortcut.as_str());
    }
    let button = ui.add_enabled(enabled, button);
    // The key is the control's shortcut, and not part of its name.
    ui.ctx().accesskit_node_builder(button.id, |n| {
        n.set_label(text);
        if let Some(shortcut) = shortcut {
            n.set_keyboard_shortcut(shortcut);
        }
    });
    button
}

/// A count of character cells or rows, as a length factor.
#[allow(clippy::cast_precision_loss)]
const fn cells(n: usize) -> f32 {
    n as f32
}

fn glyph_width(ui: &Ui) -> f32 {
    let font = TextStyle::Monospace.resolve(ui.style());
    ui.fonts_mut(|f| f.glyph_width(&font, '0'))
}

/// Dim for what locates a value, plain for the value, amber for a change.
fn colours(ui: &Ui) -> (Color32, Color32, Color32) {
    let v = ui.visuals();
    (v.weak_text_color(), v.text_color(), v.warn_fg_color)
}

fn append(job: &mut LayoutJob, font: &FontId, colour: Color32, text: &str) {
    job.append(text, 0., TextFormat::simple(font.clone(), colour));
}

fn mono(ui: &Ui, text: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    let font = TextStyle::Monospace.resolve(ui.style());
    append(&mut job, &font, ui.visuals().text_color(), text);
    job
}

/// Colour alone says nothing to a screen reader.
fn describe(ui: &Ui, response: &Response, text: &str) {
    ui.ctx()
        .accesskit_node_builder(response.id, |n| n.set_description(text));
}

fn bytes_per_row(width: f32, digits: usize) -> u64 {
    if width >= cells(digits + 68) { 16 } else { 8 }
}

fn memory_bounds(
    probe: &dyn Probe,
    cpu: &DebugCpu,
    storage: Option<AddressSpace>,
) -> memory::Region {
    let mut region = storage
        .and_then(|space| memory::Region::find(probe, space))
        .unwrap_or(memory::Region {
            space: cpu.space,
            end: last_address(cpu),
            digits: cpu.address_digits,
        });
    region.digits = region.digits.max(cpu.address_digits);
    region
}

fn access_name(probe: &dyn Probe, space: top_host_api::AccessSpace) -> &'static str {
    match space {
        top_host_api::AccessSpace::Architectural(space) => probe
            .address_spaces()
            .iter()
            .find_map(|&(id, name)| (id == space).then_some(name))
            .unwrap_or("Memory"),
        top_host_api::AccessSpace::Bus(_) => "Bus",
    }
}

const fn last_address(cpu: &DebugCpu) -> u64 {
    cpu.address_mask()
}

fn space_digits(probe: &dyn Probe, space: AddressSpace, address: u64) -> usize {
    let end = probe
        .memory_len(space)
        .and_then(|len| len.checked_sub(1))
        .or_else(|| {
            probe
                .cpus()
                .iter()
                .find(|cpu| cpu.space == space)
                .map(last_address)
        })
        .unwrap_or(0)
        .max(address);
    let min_digits = probe
        .cpus()
        .iter()
        .find(|cpu| cpu.space == space)
        .map_or(6, |cpu| cpu.address_digits.max(6));
    let digits = if end == 0 {
        1
    } else {
        (u64::BITS - end.leading_zeros()).div_ceil(4) as usize
    };
    digits.max(min_digits)
}

/// The breakpoint a typed entry that is no `$` address asks for. A probe with
/// its own port space reads a bare number as an address.
fn named_breakpoint(
    probe: &dyn Probe,
    source: SourceId,
    target: &str,
    source_available: bool,
) -> Option<Command> {
    if probe.io_space(source).is_some() {
        if let Some(pc) = parse_address(target).and_then(|v| u32::try_from(v).ok()) {
            return Some(Command::SetRule(Rule {
                source,
                selector: RuleSelector::Instruction { pc },
            }));
        }
        let a5200_bank_address = probe.a5200_video_tracking().is_some()
            && target.split_once(':').is_some_and(|(bank, address)| {
                bank.len() == 2
                    && address.len() == 4
                    && bank
                        .bytes()
                        .chain(address.bytes())
                        .all(|byte| byte.is_ascii_hexdigit())
            });
        if !a5200_bank_address && !source_available && !probe.supports_labels(source) {
            return None;
        }
    }
    Some(
        source_available
            .then(|| source::parse_rule(source, target))
            .flatten()
            .unwrap_or_else(|| Command::BreakAtLabel(target.into())),
    )
}

fn parse_address(text: &str) -> Option<u64> {
    let text = text.trim();
    let hex = text
        .strip_prefix('$')
        .or_else(|| text.strip_prefix("0x"))
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u64::from_str_radix(hex, 16).ok()
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn offset_label((name, offset): &(String, u32)) -> String {
    if *offset == 0 {
        name.clone()
    } else {
        format!("{name}+${offset:X}")
    }
}

/// `68000 $000204  main+$4  4E 71`: the plan's location line (4.1, item 6).
fn location(cpu: &DebugCpu, l: &Location) -> String {
    let mut text = format!(
        "{} ${:0width$X}",
        cpu.name,
        l.pc,
        width = cpu.address_digits
    );
    if let Some(label) = &l.label {
        text.push_str("  ");
        text.push_str(&offset_label(label));
    }
    text.push_str("  ");
    text.push_str(&hex(&l.bytes));
    if !l.complete {
        text.push_str(" …");
    }
    text
}

fn source_name(probe: &dyn Probe, source: SourceId) -> &'static str {
    probe
        .sources()
        .iter()
        .find(|(id, _)| *id == source)
        .map(|(_, name)| *name)
        .or_else(|| {
            probe
                .cpus()
                .iter()
                .find(|cpu| cpu.source == source)
                .map(|cpu| cpu.name)
        })
        .unwrap_or_else(|| crate::events::source_name(source))
}

const fn reason(hit: &DebugStop) -> &'static str {
    match hit.detail {
        StopDetail::KDebugHalt => "KDebug_Halt",
        StopDetail::Event { claim, .. } => claim,
        StopDetail::Instruction { .. } => "Breakpoint",
        StopDetail::FieldEnd => "Field end",
        StopDetail::Step(StepUnit::Over { .. }) => "Step over",
        StopDetail::Step(StepUnit::Out { .. }) => "Step out",
        StopDetail::Step(StepUnit::RunTo { .. }) => "Run to cursor",
        StopDetail::Step(StepUnit::Source { .. }) => "Step source",
        StopDetail::Step(StepUnit::Beam(top_host_api::BeamTarget::Wsync)) => "Run to WSYNC",
        StopDetail::Step(StepUnit::Beam(top_host_api::BeamTarget::Position { .. })) => {
            "Run to beam"
        }
        StopDetail::StepLimit { .. } => "Step limit",
        StopDetail::Step(_) => "Step",
        StopDetail::HandlerEntry { .. } => "Handler entry",
        StopDetail::Access { .. } => "Access",
        StopDetail::Line { .. } => "Line",
    }
}

fn access_timing(kind: top_host_api::AccessKind, phase: top_host_api::AccessPhase) -> &'static str {
    use top_host_api::{AccessKind, AccessPhase};
    match (kind, phase) {
        (AccessKind::Read, AccessPhase::Pre) => "Before read",
        (AccessKind::Read, AccessPhase::Post) => "After read",
        (AccessKind::Write, AccessPhase::Pre) => "Before write",
        (AccessKind::Write, AccessPhase::Post) => "After write",
        (AccessKind::Execute, AccessPhase::Pre) => "Before execution",
        (AccessKind::Execute, AccessPhase::Post) => "Instruction start",
    }
}

fn place(probe: &dyn Probe, hit: &DebugStop) -> String {
    if let StopDetail::StepLimit { fields, .. } = hit.detail {
        return format!("{} · {fields} fields", source_name(probe, hit.source));
    }
    if let StopDetail::Access {
        space,
        address,
        kind,
        phase,
        value,
        status,
        ..
    } = hit.detail
    {
        let address = if probe
            .io_space(hit.source)
            .is_some_and(|port_space| space == top_host_api::AccessSpace::Architectural(port_space))
        {
            address & probe.io_address_mask(hit.source)
        } else {
            address
        };
        let value = value.map_or_else(String::new, |value| format!(" = ${value:02X}"));
        let access = format!(
            "{} ${address:X}{value} · {}",
            access_name(probe, space),
            access_timing(kind, phase)
        );
        if probe.io_space(hit.source).is_some() && !probe.supports_conditional_access(hit.source) {
            return access;
        }
        let status = match status {
            Some(1) => " · Bus error",
            Some(2) => " · Open bus",
            _ => "",
        };
        if kind == top_host_api::AccessKind::Execute {
            return access;
        }
        let writer = hit.location.as_ref().map_or_else(
            || "PC unavailable".to_owned(),
            |l| format!("PC ${:X}", l.pc),
        );
        return format!("{access}{status}  {writer}");
    }
    let name = source_name(probe, hit.source);
    let cpu = probe.cpus().iter().find(|c| c.source == hit.source);
    match (&hit.location, cpu) {
        (Some(l), Some(cpu)) => location(cpu, l),
        (Some(l), None) => format!("{name} ${:X}  {}", l.pc, hex(&l.bytes)),
        (None, _) => name.into(),
    }
}

fn describe_rule(probe: &dyn Probe, rule: &Rule) -> String {
    let name = source_name(probe, rule.source);
    match rule.selector {
        RuleSelector::Instruction { pc } => {
            let digits = probe
                .cpus()
                .iter()
                .find(|c| c.source == rule.source)
                .map_or(1, |c| c.address_digits);
            // The label comes from the session, as a listing row's does.
            let label = probe
                .listing(rule.source, pc, 1)
                .ok()
                .and_then(|rows| rows.into_iter().next())
                .filter(|row| row.pc == pc)
                .and_then(|row| row.label)
                .map_or_else(String::new, |l| format!("  {}", offset_label(&l)));
            format!("{name} ${pc:0digits$X}{label}")
        }
        RuleSelector::SourceLine {
            ref file,
            line,
            bound_line,
        } => source::rule_label(name, file, line, bound_line),
        RuleSelector::GbaWatch(ref watch) => {
            let start = watch.addresses.start();
            let end = watch.addresses.end();
            let value = watch
                .value
                .map_or_else(String::new, |value| format!(" = ${value:X}"));
            format!(
                "{name} {:?} ${start:08X}–${end:08X}{value} · {}",
                watch.kind,
                watch::gba_width_label(watch.width)
            )
        }
        RuleSelector::Field { index } => format!("{name}  end of field {index}"),
        RuleSelector::Conditional {
            trigger,
            ref options,
        } => {
            let target = match trigger {
                top_host_api::RuleTrigger::Pc(pc) => format!("{name} ${pc:X}"),
                top_host_api::RuleTrigger::Event { kind, claim } => {
                    format!("{name} {}", claim.unwrap_or(crate::events::kind_name(kind)))
                }
            };
            format!(
                "{:?} {target}{}{}{}",
                options.action,
                options
                    .condition
                    .as_ref()
                    .map_or_else(String::new, |s| format!(" if {s}")),
                options
                    .every
                    .map_or_else(String::new, |n| format!(" every {n}")),
                if options.once { " once" } else { "" }
            )
        }
        RuleSelector::ConditionalAccess {
            ref access,
            ref options,
        } => watch::describe_native(probe, access, options),
        RuleSelector::Access {
            space,
            ref addresses,
            kind,
            phase,
            value,
            action,
            ..
        } => {
            let label = access_name(probe, space);
            let timing = access_timing(kind, phase);
            let range = if addresses.start() == addresses.end() {
                format!("${:X}", addresses.start())
            } else {
                format!("${:X}–${:X}", addresses.start(), addresses.end())
            };
            let value = value.map_or_else(String::new, |v| format!(" = ${v:02X}"));
            let action = if action == top_host_api::RuleAction::Mark {
                "Mark "
            } else {
                ""
            };
            format!("{action}{label} {range}{value} · {timing}")
        }
    }
}

/// What was refused, why, and what to do next.
fn explain(cmd: &Command, error: DebugError) -> String {
    match (cmd, error) {
        (Command::Workspace(_), DebugError::InvalidTarget) => {
            "Check the selected range, register and value.".into()
        }
        (Command::Workspace(_), DebugError::QueueFull) => {
            "The debugger storage limit has been reached.".into()
        }
        (Command::Workspace(_), DebugError::Unavailable) => {
            "Unavailable at this cut. Refresh the sample or pause and retry.".into()
        }
        (Command::Workspace(_), DebugError::Refused) => {
            "This action is blocked by the current mode or storage policy.".into()
        }
        (Command::BreakAtLabel(name), DebugError::InvalidTarget) => {
            format!(
                "No label \"{name}\". Prefix with the CPU name if more than one CPU defines it."
            )
        }
        (
            Command::SetRule(Rule {
                selector: RuleSelector::SourceLine { file, line, .. },
                ..
            }),
            DebugError::InvalidTarget,
        ) => format!("No code at or after {file}:{line}, or the source path is ambiguous."),
        (_, DebugError::InvalidCondition { offset }) => {
            format!("Invalid condition at byte {offset}.")
        }
        (
            Command::SetRule(Rule {
                selector:
                    RuleSelector::Access {
                        phase: top_host_api::AccessPhase::Pre,
                        ..
                    },
                ..
            }),
            DebugError::Unsupported,
        ) => "This session does not support before-access watchpoints.".into(),
        (
            Command::SetRule(Rule {
                selector: RuleSelector::Access { .. },
                ..
            }),
            DebugError::Unsupported,
        ) => "This session does not support a watchpoint with that address range or filter.".into(),
        (
            Command::SetRule(Rule {
                selector: RuleSelector::Access { .. },
                ..
            }),
            DebugError::InvalidTarget,
        ) => "Check the address range and value width for this CPU.".into(),
        (_, DebugError::InvalidTarget) => "That address is outside this CPU's space.".into(),
        (_, DebugError::Refused) => {
            "Refused: integrity mode is on. Turn it off to use the debugger.".into()
        }
        (_, DebugError::UnknownRule) => "That breakpoint is already gone.".into(),
        (_, DebugError::Unavailable) => "Not available at this point of the run.".into(),
        (_, DebugError::QueueFull) => "The session has no rule numbers left.".into(),
        (_, DebugError::IntegrityRequiresColdBoot) => {
            "Start the game again to enter integrity mode.".into()
        }
        (_, DebugError::IntegrityOption(message) | DebugError::RefusedBecause(message)) => {
            message.into()
        }
        (_, DebugError::Unsupported) => "This session cannot do that.".into(),
    }
}

#[cfg(test)]
#[allow(clippy::duplicate_mod)] // Also compiled in the separate shell integration test.
#[path = "../tests/support/vdp.rs"]
mod vdp_fixture;

#[cfg(test)]
#[test]
fn md_write_watch_describes_the_range_value_writer_and_both_instants() {
    use top_host_api::{AccessKind, AccessPhase, AccessSpace, RuleAction};
    let probe = vdp_fixture::Synthetic::default();
    let cpu = probe.cpus()[0];
    let watch = WatchEditor {
        address: "$ff0000".into(),
        end: "FF0004".into(),
        value: "BEEF".into(),
        action: RuleAction::Mark,
        ..Default::default()
    };
    let rule = watch.md_rule(&cpu, 3).unwrap();
    assert_eq!(
        describe_rule(&probe, &rule),
        "Mark Mega Drive memory $FF0000–$FF0004 = $BEEF · After write"
    );
    let stop = DebugStop {
        at: Time::md(99),
        source: cpu.source,
        occurrence: 0,
        rule_id: 1,
        pending: false,
        detail: StopDetail::Access {
            space: AccessSpace::Architectural(cpu.space),
            address: 0xff_0002,
            kind: AccessKind::Write,
            lanes: 3,
            phase: AccessPhase::Post,
            value: Some(0xbeef),
            status: Some(0),
        },
        location: Some(Location {
            pc: 0x104,
            bytes: vec![0x33, 0xc0],
            complete: true,
            label: None,
        }),
        activity: None,
    };
    let mut debugger = Debugger::default();
    debugger.record_stop(
        &probe,
        &StopReason {
            cut: Time::md(100),
            stops: vec![stop],
            device_errors: Vec::new(),
            step_pending: false,
            field_target: Time::md(200),
            field_finalized: false,
        },
    );
    let line = &debugger.log[0];
    assert!(line.contains("effect 99  cut 100"));
    assert!(line.contains("$FF0002 = $BEEF"));
    assert!(line.contains("PC $104"));
}

#[test]
fn a_stop_line_ends_with_the_cpu_activity() {
    use top_host_api::{CpuAccess, CpuActivity, CycleKind, RegisterChange};
    let mut hit = DebugStop {
        at: Time::md(99),
        source: SourceId(1),
        occurrence: 0,
        rule_id: 1,
        pending: false,
        detail: StopDetail::Step(StepUnit::Instruction {
            master: SourceId(1),
        }),
        location: None,
        activity: None,
    };
    assert_eq!(activity(&hit), "");
    let access = |kind, pending| {
        Some(CpuAccess {
            address: 0xff_0002,
            kind,
            pending,
        })
    };
    let change = |before, after| RegisterChange {
        name: "A0",
        before,
        after,
    };
    let mut seen = CpuActivity {
        access: access(CycleKind::Fetch, false),
        address_registers: Vec::new(),
        exception_vector: None,
        interrupt_accepted: false,
    };
    hit.activity = Some(seen.clone());
    assert_eq!(activity(&hit), "");
    seen.access = access(CycleKind::Write, true);
    seen.address_registers = vec![change(0x100, 0x101), change(0x101, 0x100)];
    seen.exception_vector = Some(30);
    seen.interrupt_accepted = true;
    hit.activity = Some(seen);
    let rest = "  A0 $100 to $101  A0 $101 to $100  exception vector 30  interrupt accepted";
    assert_eq!(activity(&hit), format!("  write $FF0002 pending{rest}"));
    hit.detail = StopDetail::Access {
        space: top_host_api::AccessSpace::Architectural(AddressSpace(0)),
        address: 0xff_0002,
        kind: top_host_api::AccessKind::Write,
        lanes: 3,
        phase: top_host_api::AccessPhase::Post,
        value: None,
        status: None,
    };
    assert_eq!(activity(&hit), rest);
}
