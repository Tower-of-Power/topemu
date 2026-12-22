// SPDX-License-Identifier: MPL-2.0
//! Memory and register transactions, instruction tracing and code/data coverage.
use super::super::{hex, parse_address, source_name, space_digits};
use super::{CdlPage, TraceMeta};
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
    cdl_export: Option<CdlExport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CdlExport {
    Ca65,
    Mads,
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

pub(super) fn bytes(text: &str) -> Option<Vec<u8>> {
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

fn cpus(ui: &mut Ui, probe: &dyn Probe, selected: &mut TraceCpuMask, supported: TraceCpuMask) {
    let choices = probe.trace_cpu_choices();
    if choices.is_empty() {
        return;
    }
    if choices.len() == 1 {
        let (mask, label) = choices[0];
        *selected = mask;
        ui.label(label);
        return;
    }
    let all_label = if choices.len() == 2 {
        "Both CPUs"
    } else {
        "All CPUs"
    };
    ui.selectable_value(selected, supported, all_label);
    for (mask, label) in choices {
        ui.selectable_value(selected, mask, format!("{label} only"));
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
            let digits = space_digits(probe, freeze.space, freeze.address);
            ui.horizontal_wrapped(|ui| {
                let remove = ui.button("Remove");
                ui.ctx().accesskit_node_builder(remove.id, |node| {
                    node.set_label(format!(
                        "Remove freeze #{} · {} ${:0digits$X}",
                        freeze.id,
                        name(probe, freeze.space),
                        freeze.address
                    ));
                });
                if remove.clicked() {
                    action = Some(Action::RemoveFreeze(freeze.id));
                }
                ui.monospace(format!(
                    "{} ${:0digits$X} · {} bytes · {}",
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
            egui::CollapsingHeader::new(format!(
                "#{} · {:?} · tick {} · {} changes",
                entry.seq,
                entry.origin,
                entry.cut.edge,
                entry.changes.len()
            ))
            .id_salt(("mutation entry", entry.seq))
            .show(ui, |ui| {
                for change in &entry.changes {
                    match change {
                        MutationChange::Memory {
                            space,
                            address,
                            before,
                            after,
                        } => {
                            let digits = space_digits(probe, *space, *address);
                            ui.monospace(format!(
                                "{} ${address:0digits$X}   {} → {}",
                                name(probe, *space),
                                preview(before),
                                preview(after)
                            ))
                        }
                        MutationChange::Register {
                            master,
                            name,
                            before,
                            after,
                        } => ui.monospace(format!(
                            "{} {name}   ${before:X} → ${after:X}",
                            source_name(probe, *master)
                        )),
                    };
                }
            });
        }
        action
    }

    fn memory(&mut self, ui: &mut Ui, probe: &dyn Probe) -> Option<Action> {
        let editable = probe.editable_spaces();
        let first = *editable.first()?;
        let space = self.space.get_or_insert(first);
        if !editable.contains(space) {
            *space = first;
        }
        ui.horizontal_wrapped(|ui| {
            ComboBox::new("inspection storage", "Storage")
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
            ComboBox::new("inspection register", "Register")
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
        meta: &TraceMeta,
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
                cpus(ui, probe, &mut self.trace.cpus, supported);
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
        let height = ui.text_style_height(&TextStyle::Monospace);
        ScrollArea::both()
            .id_salt("trace records")
            .max_height(440.)
            .show_rows(ui, height, log.entries.len(), |ui, range| {
                for index in range {
                    let raw_index = log.entries.len() - 1 - index;
                    let entry = &log.entries[raw_index];
                    let cpu_info = probe.cpus().iter().find(|c| c.source == entry.source);
                    let name =
                        cpu_info.map_or_else(|| source_name(probe, entry.source), |c| c.name);
                    let (decoded_text, cached_symbol) = meta
                        .get(raw_index)
                        .map_or((None, None), |(text, sym)| (text.as_deref(), sym.as_ref()));
                    let instruction =
                        decode_trace_instruction(probe, supported, entry, decoded_text);
                    let regs = entry
                        .registers
                        .map_or_else(String::new, |r| format!("  {}", register_summary(r)));
                    let symbol = cached_symbol
                        .cloned()
                        .or_else(|| probe.symbol_at(entry.source, entry.pc, entry.bank))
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
                    let mut timing = String::new();
                    if let Some(detail) = entry.snes {
                        use core::fmt::Write as _;
                        if let Some([e, m, x]) = detail.emx {
                            let _ = write!(
                                timing,
                                "  E={} M={} X={}",
                                u8::from(e),
                                u8::from(m),
                                u8::from(x)
                            );
                        }
                        if let Some(ticks) = detail.ticks {
                            let _ = write!(timing, "  {ticks} ticks");
                        }
                    }
                    let address = trace_address(cpu_info, entry);
                    ui.monospace(format!(
                        "{:>12}  {name:5}  {address}  {instruction}{timing}{regs}{symbol}",
                        entry.cut.edge
                    ));
                }
            });
        action
    }

    pub(super) const fn cdl_export_requested(&self) -> Option<CdlExport> {
        self.cdl_export
    }

    pub(super) fn cdl_export_result(
        &mut self,
        ui: &Ui,
        result: Option<&Result<String, top_host_api::DebugError>>,
        a5200: bool,
    ) {
        if self.cdl_export.is_some()
            && let Some(result) = result
        {
            self.cdl_export = None;
            self.export_note = match result {
                Ok(source) => {
                    ui.ctx().copy_text(source.clone());
                    if a5200 {
                        top_i18n::t!("shell-a5200-cdl-copied")
                    } else {
                        top_i18n::t!("shell-pce-cdl-copied")
                    }
                }
                Err(_) => top_i18n::t!("shell-pce-cdl-export-error"),
            };
        }
    }

    pub(super) fn cdl_request(&self) -> Option<(Option<AddressSpace>, u64)> {
        Some((
            self.coverage,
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
        page: Option<&CdlPage>,
    ) -> Option<Action> {
        ui.heading("Code and data coverage");
        let mut action = None;
        let supported = probe.trace_cpus();
        if !self.cdl.cpus.is_valid_for(supported) && !supported.is_empty() {
            self.cdl.cpus = supported;
        }
        if let Some(config) = summary.config {
            self.cdl = config;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(summary.config.is_none(), |ui| {
                cpus(ui, probe, &mut self.cdl.cpus, supported);
            });
            if summary.config.is_some() {
                if ui.button("Stop and discard").clicked() {
                    action = Some(Action::Cdl(None));
                }
                if ui.button("Clear coverage").clicked() {
                    action = Some(Action::ClearCdl);
                }
                let a5200 = probe.a5200_video_tracking().is_some();
                let pce = probe
                    .cpus()
                    .iter()
                    .any(|cpu| cpu.name == top_host_api::PCE_CPU_NAME);
                for (visible, label, dialect) in [
                    (
                        a5200 || pce,
                        top_i18n::t!("shell-pce-cdl-copy"),
                        CdlExport::Ca65,
                    ),
                    (
                        a5200,
                        top_i18n::t!("shell-a5200-cdl-copy-mads"),
                        CdlExport::Mads,
                    ),
                ] {
                    if visible
                        && ui
                            .add_enabled(self.cdl_export.is_none(), egui::Button::new(label))
                            .clicked()
                    {
                        self.cdl_export = Some(dialect);
                        self.export_note.clear();
                    }
                }
                // The Atari 2600 exports what it logged as assembler source.
                if supported == TraceCpuMask::M6507 && ui.button("Copy DASM source").clicked() {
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
        let active_space = self
            .coverage
            .filter(|s| summary.spaces.iter().any(|row| row.space == *s))
            .or_else(|| summary.spaces.first().map(|row| row.space));
        for row in &summary.spaces {
            let selected = active_space == Some(row.space);
            if ui.selectable_label(selected,format!("{} · {} code · {} operand · {} read · {} written · {} modified · {} unseen",name(probe,row.space),row.code_bytes,row.operand_bytes,row.data_read_bytes,row.data_write_bytes,row.modified_code_bytes,row.unclassified_bytes)).clicked(){
                self.coverage=Some(row.space);
                self.start.clear();
            }
        }
        ui.horizontal(|ui| field(ui, "Hex offset (default 0)", &mut self.start, 92.));
        let requested_start = self.cdl_request().map(|(_, start)| start);
        if let Some(page) = page.filter(|(id, start, _, _)| {
            Some(*id) == active_space && requested_start == Some(*start)
        }) {
            show_cdl_page(ui, probe, supported, page);
        } else {
            ui.weak("Choose a valid offset in the selected space.");
        }
        action
    }
}

fn trace_address(cpu: Option<&DebugCpu>, entry: &top_host_api::TraceEntry) -> String {
    if cpu.is_some_and(|cpu| cpu.name == top_host_api::PCE_CPU_NAME)
        && let Some(bank) = entry.bank
    {
        format!("{bank:02X}:{:04X}", entry.pc)
    } else {
        let digits = cpu.map_or(6, |cpu| cpu.address_digits);
        format!("${:0digits$X}", entry.pc)
    }
}

fn decode_trace_instruction(
    probe: &dyn Probe,
    supported: TraceCpuMask,
    entry: &top_host_api::TraceEntry,
    cached: Option<&str>,
) -> String {
    if let Some(text) = cached {
        return text.to_owned();
    }
    let raw = entry.instruction_bytes();
    if let Some(text) = probe.disassemble_trace(entry) {
        return text;
    }
    if supported == TraceCpuMask::M6507 {
        u16::try_from(entry.pc)
            .ok()
            .and_then(|pc| top_probe::mos6502::decode(pc, raw))
            .map_or_else(|| hex(raw), |row| row.text.clone())
    } else if supported.contains(TraceCpuMask::M68K) && entry.source == SourceId(1) {
        decode(Cpu::M68k, entry.pc, raw).map_or_else(|| hex(raw), |line| line.instruction)
    } else if supported.contains(TraceCpuMask::Z80) && entry.source == SourceId(2) {
        decode(Cpu::Z80, entry.pc, raw).map_or_else(|| hex(raw), |line| line.instruction)
    } else {
        hex(raw)
    }
}

fn show_cdl_page(ui: &mut Ui, probe: &dyn Probe, supported: TraceCpuMask, page: &CdlPage) {
    let (id, start, flags, symbols) = page;
    let markers = cdl_cpu_markers(
        supported,
        probe
            .cpus()
            .iter()
            .any(|cpu| cpu.source == top_host_api::GBA_ARM),
    );
    let cpus = if markers.is_empty() {
        String::new()
    } else {
        let list: Vec<_> = markers.iter().map(|(_, _, label)| *label).collect();
        format!(", {}", list.join(", "))
    };
    ui.label(format!(
        "{} · C code, O operand, R read, W write, M modified{cpus}",
        name(probe, *id)
    ));
    for (i, chunk) in flags.chunks(8).enumerate() {
        let cells = chunk
            .iter()
            .map(|&f| classification(f, &markers))
            .collect::<Vec<_>>()
            .join(" ");
        let at = start + i as u64 * 8;
        let digits = space_digits(probe, *id, at);
        let symbol = symbols
            .get(i)
            .and_then(Option::as_ref)
            .cloned()
            .or_else(|| probe.space_symbol(*id, at))
            .map_or_else(String::new, |(label, offset)| {
                if offset == 0 {
                    format!("  {label}")
                } else {
                    format!("  {label}+${offset:X}")
                }
            });
        ui.monospace(format!("${at:0digits$X}  {cells}{symbol}"));
    }
}

fn preview(data: &[u8]) -> String {
    if data.len() > 12 {
        format!("{} …", hex(&data[..12]))
    } else {
        hex(data)
    }
}

fn cdl_cpu_markers(supported: TraceCpuMask, gba: bool) -> Vec<(CdlFlags, char, &'static str)> {
    if gba {
        return vec![
            (top_host_api::GBA_CDL_ARM, 'A', "A ARM"),
            (top_host_api::GBA_CDL_THUMB, 'T', "T Thumb"),
        ];
    }
    let mut markers = Vec::new();
    if supported.contains(TraceCpuMask::M68K) {
        markers.push((CdlFlags::M68K, '6', "6 68000"));
    }
    if supported.contains(TraceCpuMask::TLCS900H) {
        markers.push((CdlFlags::TLCS900H, 'T', "T TLCS-900/H"));
    }
    if supported.contains(TraceCpuMask::Z80) {
        markers.push((CdlFlags::Z80, 'Z', "Z Z80"));
    }
    markers
}

fn classification(flags: CdlFlags, markers: &[(CdlFlags, char, &'static str)]) -> String {
    let mut out: String = [
        (CdlFlags::CODE, 'C'),
        (CdlFlags::OPERAND, 'O'),
        (CdlFlags::DATA_READ, 'R'),
        (CdlFlags::DATA_WRITE, 'W'),
        (CdlFlags::MODIFIED_CODE, 'M'),
    ]
    .into_iter()
    .map(|(bit, c)| if flags.contains(bit) { c } else { '.' })
    .collect();
    for &(bit, c, _) in markers {
        out.push(if flags.contains(bit) { c } else { '.' });
    }
    out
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
        TraceRegisters::W65c816 {
            a,
            x,
            y,
            s,
            d,
            dbr,
            p,
        } => {
            return format!(
                "A={a:04X} X={x:04X} Y={y:04X} S={s:04X} D={d:04X} DBR={dbr:02X} P={p:02X}"
            );
        }
        TraceRegisters::Spc700 { a, x, y, sp, psw } => {
            return format!("A={a:02X} X={x:02X} Y={y:02X} SP={sp:02X} PSW={psw:02X}");
        }
        TraceRegisters::GbaArm {
            args: [r0, r1, r2, r3],
            sp,
            cpsr,
        } => {
            return format!(
                "R0={r0:08X} R1={r1:08X} R2={r2:08X} R3={r3:08X} SP={sp:08X} CPSR={cpsr:08X}"
            );
        }
        TraceRegisters::V810 { gpr, psw } => {
            return format!("SP={:08X} LP={:08X} PSW={psw:08X}", gpr[3], gpr[31]);
        }
        TraceRegisters::Huc6280 { a, x, y, s, p, mpr } => {
            return format!(
                "A={a:02X} X={x:02X} Y={y:02X} S={s:02X} P={p:02X} MPR={}",
                hex(&mpr)
            );
        }
        TraceRegisters::Mos6502 { a, x, y, s, p } => {
            return format!("A={a:02X} X={x:02X} Y={y:02X} S={s:02X} P={p:02X}");
        }
    };
    format_registers(&snapshot)
}
