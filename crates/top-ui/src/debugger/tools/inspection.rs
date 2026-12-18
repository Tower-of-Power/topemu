// SPDX-License-Identifier: MPL-2.0
//! Memory and register transactions, instruction tracing and code/data coverage.
use super::super::{hex, parse_address};
use egui::{Button, ComboBox, ScrollArea, TextEdit, TextStyle, Ui};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugCpu, FreezeEntry, MAX_TRACE_CAPACITY,
    MutationChange, Probe, RegisterPoke, SourceId, TraceConfig, TraceCpuMask, TraceLogView,
    TranscriptView, WorkspaceCommand as Action,
};
use top_probe::listing::{Cpu, decode};

#[derive(Default)]
pub(super) struct Inspection {
    space: Option<AddressSpace>,
    offset: String,
    bytes: String,
    length: Option<u64>,
    register: Option<(SourceId, &'static str)>,
    value: String,
    trace: TraceConfig,
    trace_seeded: bool,
    cdl: CdlConfig,
    coverage: Option<AddressSpace>,
    start: String,
    /// What the last source export did.
    export_note: String,
}

fn name(probe: &dyn Probe, space: AddressSpace) -> &'static str {
    probe
        .address_spaces()
        .iter()
        .find(|(id, _)| *id == space)
        .map_or("Unknown", |(_, s)| *s)
}

fn field(ui: &mut Ui, label: &str, text: &mut String, width: f32) {
    let title = ui.label(label);
    ui.add(
        TextEdit::singleline(text)
            .desired_width(width)
            .font(TextStyle::Monospace)
            .char_limit(12288),
    )
    .labelled_by(title.id);
}

fn bytes(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<_> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if digits.is_empty() || digits.len() > 8192 || !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

fn cpus(ui: &mut Ui, selected: &mut TraceCpuMask, supported: TraceCpuMask) {
    if supported == TraceCpuMask::TLCS900H {
        ui.label("TLCS-900/H");
        return;
    }
    if supported == TraceCpuMask::M6507 {
        *selected = supported;
        ui.label("6507");
        return;
    }
    // The Pocket has a TLCS-900/H and a Z80 sound CPU. The Mega Drive family has a 68000.
    let options = if supported.contains(TraceCpuMask::TLCS900H) {
        [
            (supported, "Both CPUs"),
            (TraceCpuMask::TLCS900H, "TLCS-900/H only"),
            (TraceCpuMask::Z80, "Z80 only"),
        ]
    } else {
        [
            (TraceCpuMask::BOTH, "Both CPUs"),
            (TraceCpuMask::M68K, "68000 only"),
            (TraceCpuMask::Z80, "Z80 only"),
        ]
    };
    for (mask, label) in options {
        ui.selectable_value(selected, mask, label);
    }
}

impl Inspection {
    pub(super) fn edits(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        cpu: &DebugCpu,
        running: bool,
        log: &TranscriptView,
        freezes: &[FreezeEntry],
    ) -> Option<Action> {
        let mut action = None;
        ui.heading("Memory and registers");
        if running {
            ui.label("Pause to edit a value or freeze the current bytes.");
        } else {
            ui.weak("Edits mark the session as modified. Enter offsets and values in hexadecimal.");
        }
        ui.add_enabled_ui(!running, |ui| {
            if let Some(cmd) = self.memory(ui, probe) {
                action = Some(cmd);
            }
            if let Some(cmd) = self.registers(ui, probe, cpu) {
                action = Some(cmd);
            }
        });
        ui.separator();
        ui.strong(format!("Frozen ranges · {}", freezes.len()));
        for freeze in freezes {
            ui.horizontal_wrapped(|ui| {
                let remove = ui.button("Remove");
                ui.ctx().accesskit_node_builder(remove.id, |node| {
                    node.set_label(format!(
                        "Remove freeze #{} · {} ${:06X}",
                        freeze.id,
                        name(probe, freeze.space),
                        freeze.address
                    ));
                });
                if remove.clicked() {
                    action = Some(Action::RemoveFreeze(freeze.id));
                }
                ui.monospace(format!(
                    "{} ${:06X} · {} bytes · {}",
                    name(probe, freeze.space),
                    freeze.address,
                    freeze.bytes.len(),
                    preview(&freeze.bytes)
                ));
            });
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Edit history");
            if ui
                .add_enabled(!running && log.can_undo, Button::new("Undo"))
                .clicked()
            {
                action = Some(Action::Undo);
            }
            if ui
                .add_enabled(!running && log.can_redo, Button::new("Redo"))
                .clicked()
            {
                action = Some(Action::Redo);
            }
            if log.lost_entries != 0 {
                ui.label(format!("{} older entries evicted", log.lost_entries));
            }
        });
        for entry in log.entries.iter().rev() {
            ui.collapsing(
                format!(
                    "#{} · {:?} · tick {} · {} changes",
                    entry.seq,
                    entry.origin,
                    entry.cut.edge,
                    entry.changes.len()
                ),
                |ui| {
                    for change in &entry.changes {
                        match change {
                            MutationChange::Memory {
                                space,
                                address,
                                before,
                                after,
                            } => ui.monospace(format!(
                                "{} ${address:06X}   {} → {}",
                                name(probe, *space),
                                preview(before),
                                preview(after)
                            )),
                            MutationChange::Register {
                                master,
                                name,
                                before,
                                after,
                            } => ui.monospace(format!(
                                "{} {name}   ${before:X} → ${after:X}",
                                cpu_name(*master)
                            )),
                        };
                    }
                },
            );
        }
        action
    }

    fn memory(&mut self, ui: &mut Ui, probe: &dyn Probe) -> Option<Action> {
        let editable = probe.editable_spaces();
        let space = self.space.get_or_insert(AddressSpace(3));
        if !editable.contains(space) {
            *space = *editable.first()?;
        }
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_label("Storage")
                .selected_text(name(probe, *space))
                .show_ui(ui, |ui| {
                    for &id in &editable {
                        ui.selectable_value(space, id, name(probe, id));
                    }
                });
            field(ui, "Offset", &mut self.offset, 82.);
            field(ui, "Bytes", &mut self.bytes, 160.);
        });
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            let address = parse_address(&self.offset);
            let write = address.zip(bytes(&self.bytes));
            if ui
                .add_enabled(write.is_some(), Button::new("Write bytes"))
                .clicked()
            {
                action = write.map(|(at, data)| Action::Write(*space, at, data));
            }
            ui.separator();
            let len = self.length.get_or_insert(1);
            ui.add(egui::DragValue::new(len).range(1..=65536).suffix(" bytes"));
            if ui
                .add_enabled(address.is_some(), Button::new("Freeze current bytes"))
                .clicked()
            {
                action = address.map(|at| Action::Freeze(*space, at, *len));
            }
        });
        action
    }

    fn registers(&mut self, ui: &mut Ui, probe: &dyn Probe, cpu: &DebugCpu) -> Option<Action> {
        let registers = probe.registers(cpu.source).ok()?;
        let first = registers.first()?;
        if self.register.is_none_or(|(master, _)| master != cpu.source) {
            self.register = Some((cpu.source, first.name));
            self.value.clear();
        }
        let (_, reg) = self.register.as_mut()?;
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_label("Register")
                .selected_text(*reg)
                .show_ui(ui, |ui| {
                    for item in &registers {
                        if ui
                            .selectable_value(
                                reg,
                                item.name,
                                format!("{}  ${:X}", item.name, item.value),
                            )
                            .changed()
                        {
                            self.value.clear();
                        }
                    }
                });
            if let Some(item) = registers.iter().find(|r| r.name == *reg) {
                ui.monospace(format!("${:X}", item.value));
            }
            field(ui, "New value", &mut self.value, 100.);
            let value = parse_address(&self.value);
            if ui
                .add_enabled(value.is_some(), Button::new("Write register"))
                .clicked()
            {
                return value.map(|value| {
                    Action::Poke(RegisterPoke {
                        master: cpu.source,
                        name: reg,
                        value,
                    })
                });
            }
            None
        })
        .inner
    }

    pub(super) fn trace(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        log: &TraceLogView,
    ) -> Option<Action> {
        let mut action = None;
        ui.heading("Instruction trace");
        let supported = probe.trace_cpus();
        // The probe, not the Mega Drive default, says which CPUs this system traces.
        if !self.trace_seeded || !self.trace.is_valid_for(supported) {
            if let Some(config) = probe.default_trace_config() {
                self.trace = config;
            }
            self.trace_seeded = true;
        }
        if let Some(config) = log.config {
            self.trace = config;
        }
        ui.add_enabled_ui(log.config.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                cpus(ui, &mut self.trace.cpus, supported);
                ui.add(
                    egui::DragValue::new(&mut self.trace.capacity)
                        .range(1..=MAX_TRACE_CAPACITY)
                        .suffix(" entries"),
                );
                ui.checkbox(&mut self.trace.capture_registers, "Registers");
            });
        });
        ui.horizontal_wrapped(|ui| {
            if log.config.is_some() {
                if ui.button("Stop and discard").clicked() {
                    action = Some(Action::Trace(None));
                }
                if ui.button("Clear trace").clicked() {
                    action = Some(Action::ClearTrace);
                }
                ui.label(format!(
                    "{} recorded · {} evicted · newest first",
                    log.total_recorded, log.dropped
                ));
            } else if ui.button("Start trace").clicked() {
                action = Some(Action::Trace(Some(self.trace)));
            }
        });
        let mos = supported == TraceCpuMask::M6507;
        let height = ui.text_style_height(&TextStyle::Monospace);
        ScrollArea::both()
            .id_salt("trace records")
            .max_height(440.)
            .show_rows(ui, height, log.entries.len(), |ui, range| {
                for index in range {
                    let entry = &log.entries[log.entries.len() - 1 - index];
                    let raw = entry.instruction_bytes();
                    let (name, instruction) = if mos {
                        // The 6507 shares a source number with the 68000, so the probe says.
                        let line = u16::try_from(entry.pc)
                            .ok()
                            .and_then(|pc| top_probe::mos6502::decode(pc, raw));
                        (
                            "6507",
                            line.map_or_else(|| hex(raw), |row| row.text.clone()),
                        )
                    } else {
                        let cpu = if entry.source == SourceId(1) {
                            Cpu::M68k
                        } else {
                            Cpu::Z80
                        };
                        (
                            cpu_name(entry.source),
                            decode(cpu, entry.pc, raw)
                                .map_or_else(|| hex(raw), |line| line.instruction),
                        )
                    };
                    let regs = entry
                        .registers
                        .map_or_else(String::new, |r| format!("  {}", register_summary(r)));
                    // A program's names, qualified by the bank the byte came from.
                    let symbol = probe
                        .symbol_at(entry.source, entry.pc, entry.bank)
                        .map_or_else(String::new, |(label, offset)| {
                            let bank = entry
                                .bank
                                .map_or_else(String::new, |bank| format!("{bank:X}:"));
                            if offset == 0 {
                                format!("  {bank}{label}")
                            } else {
                                format!("  {bank}{label}+${offset:X}")
                            }
                        });
                    ui.monospace(format!(
                        "{:>12}  {name:5}  ${:06X}  {instruction}{regs}{symbol}",
                        entry.cut.edge, entry.pc
                    ));
                }
            });
        action
    }

    pub(super) fn cdl_request(&self) -> Option<(AddressSpace, u64)> {
        Some((
            self.coverage.unwrap_or(AddressSpace(2)),
            if self.start.is_empty() {
                0
            } else {
                parse_address(&self.start)?
            },
        ))
    }

    pub(super) fn cdl(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        summary: &CdlSummary,
        page: Option<&(AddressSpace, u64, Vec<CdlFlags>)>,
    ) -> Option<Action> {
        ui.heading("Code and data coverage");
        let mut action = None;
        if let Some(config) = summary.config {
            self.cdl = config;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(summary.config.is_none(), |ui| {
                let supported = if probe.trace_cpus() == TraceCpuMask::M6507 {
                    TraceCpuMask::M6507
                } else {
                    TraceCpuMask::BOTH
                };
                cpus(ui, &mut self.cdl.cpus, supported);
            });
            if summary.config.is_some() {
                if ui.button("Stop and discard").clicked() {
                    action = Some(Action::Cdl(None));
                }
                if ui.button("Clear coverage").clicked() {
                    action = Some(Action::ClearCdl);
                }
                // The Atari 2600 exports what it logged as assembler source.
                if probe.trace_cpus() == TraceCpuMask::M6507
                    && ui.button("Copy DASM source").clicked()
                {
                    self.export_note = match probe.cdl_export_source() {
                        Ok(source) => {
                            let note = format!(
                                "Copied {} bytes of DASM source to the clipboard.",
                                source.len()
                            );
                            ui.ctx().copy_text(source);
                            note
                        }
                        Err(error) => format!("The source cannot be exported ({error:?})."),
                    };
                }
            } else if ui.button("Start logging").clicked() {
                action = Some(Action::Cdl(Some(self.cdl)));
            }
        });
        if summary.config.is_none() {
            return action;
        }
        ui.label(format!(
            "{} writes to executed code · counts in bytes",
            summary.ram_code_writes
        ));
        if !self.export_note.is_empty() {
            ui.label(&self.export_note);
        }
        for row in &summary.spaces {
            let selected = self.coverage.unwrap_or(AddressSpace(2)) == row.space;
            if ui.selectable_label(selected,format!("{} · {} code · {} operand · {} read · {} written · {} modified · {} unseen",name(probe,row.space),row.code_bytes,row.operand_bytes,row.data_read_bytes,row.data_write_bytes,row.modified_code_bytes,row.unclassified_bytes)).clicked(){
                self.coverage=Some(row.space);
                self.start.clear();
            }
        }
        ui.horizontal(|ui| field(ui, "Hex offset (default 0)", &mut self.start, 92.));
        if let Some((id, start, flags)) =
            page.filter(|(id, start, _)| Some((*id, *start)) == self.cdl_request())
        {
            let cpus = if probe.trace_cpus() == TraceCpuMask::M6507 {
                ""
            } else {
                ", 6 68000, Z Z80"
            };
            ui.label(format!(
                "{} · C code, O operand, R read, W write, M modified{cpus}",
                name(probe, *id)
            ));
            for (i, chunk) in flags.chunks(8).enumerate() {
                let cells = chunk
                    .iter()
                    .map(|&f| classification(f))
                    .collect::<Vec<_>>()
                    .join(" ");
                let at = start + i as u64 * 8;
                // The name at the row's first byte, where the system has names.
                let symbol =
                    probe
                        .space_symbol(*id, at)
                        .map_or_else(String::new, |(label, offset)| {
                            if offset == 0 {
                                format!("  {label}")
                            } else {
                                format!("  {label}+${offset:X}")
                            }
                        });
                ui.monospace(format!("${at:06X}  {cells}{symbol}"));
            }
        } else {
            ui.weak("Choose a valid offset in the selected space.");
        }
        action
    }
}

fn cpu_name(id: SourceId) -> &'static str {
    if id == SourceId(1) { "68000" } else { "Z80" }
}

fn preview(data: &[u8]) -> String {
    if data.len() > 12 {
        format!("{} …", hex(&data[..12]))
    } else {
        hex(data)
    }
}

fn classification(flags: CdlFlags) -> String {
    [
        (CdlFlags::CODE, 'C'),
        (CdlFlags::OPERAND, 'O'),
        (CdlFlags::DATA_READ, 'R'),
        (CdlFlags::DATA_WRITE, 'W'),
        (CdlFlags::MODIFIED_CODE, 'M'),
        (CdlFlags::M68K, '6'),
        (CdlFlags::Z80, 'Z'),
    ]
    .into_iter()
    .map(|(bit, c)| if flags.contains(bit) { c } else { '.' })
    .collect()
}

fn register_summary(registers: top_host_api::TraceRegisters) -> String {
    use top_host_api::TraceRegisters;
    use top_probe::trace::{TraceRegisterSnapshot, format_registers};
    let snapshot = match registers {
        TraceRegisters::M68k { d, a, sr } => TraceRegisterSnapshot::M68k { d, a, sr },
        TraceRegisters::Z80 {
            af,
            bc,
            de,
            hl,
            ix,
            iy,
            sp,
            i,
            r,
            iff1,
            iff2,
            im,
        } => TraceRegisterSnapshot::Z80 {
            af,
            bc,
            de,
            hl,
            ix,
            iy,
            sp,
            i,
            r,
            iff1,
            iff2,
            im,
        },
        TraceRegisters::Tlcs900h { sr, f_alt, .. } => return format!("SR={sr:04X} F'={f_alt:02X}"),
        TraceRegisters::Mos6502 { a, x, y, s, p } => {
            return format!("A={a:02X} X={x:02X} Y={y:02X} S={s:02X} P={p:02X}");
        }
    };
    format_registers(&snapshot)
}
