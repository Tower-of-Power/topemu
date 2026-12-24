// SPDX-License-Identifier: MPL-2.0
//! The debugger of an Atari 2600 session: the armed run and the `Probe` view.
//!
//! An armed session runs each field through the stoppable core entry and keeps
//! the retained prefix of a stopped field (its picture and its sound) so that the
//! continuation completes the same field a run without stops would have produced.
//! With nothing armed and no stopped field the session runs `Play`, as before.
//! The rules and steps live in [`crate::debug::a2600`].

use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use top_core::{
    RunOutcome as Core,
    a2600::{A2600DebugExt, A2600Ext, FrameRun, FrameWorkspace, MAX_FIELD_TICKS, Retain},
    av::{FieldPrefix, FieldWriter, FrameSink, PixelCode, Span},
};
use top_host_api::{
    A2600Debug, A2600EventsView, A2600FaultsView, A2600ProfilerView, A2600RenderFrame,
    A2600RenderOptions, AddressSpace, AudioSink, BeamPosition, CdlConfig, CdlFlags, CdlSummary,
    DebugCpu, DebugError, DeviceFault, Diagnostic, FreezeEntry, LastWriter, ListingLine, Location,
    MAX_PROFILE_SYMBOL_BYTES, MemorySearchPage, MemorySearchRefinement, MemorySearchRequest,
    MemorySearchRevision, MemorySearchSummary, PcmBatch, Probe, Register, RegisterPoke, Rule,
    RuleHit, RuleId, RuleStatus, RunControl, RunOutcome, SourceId, SourceView, StepUnit,
    StopReason, Time, TraceConfig, TraceCpuMask, TraceLogView, TranscriptView,
};
use top_probe::{
    a2600::{A2600Symbols, export_dasm},
    mos6502,
};

use super::{A2600Session, FrameDigests, PCM_RATE, apply_cheats, render::DebugRender};
use crate::{
    PauseHandle, Pcm,
    debug::a2600::{BUS, CART_RAM, M6507, RAM, RIOT, ROM, TIA, TIA_WRITES, bank_image, location},
    debug::{a2600_cdl::Cdl, a2600_collect::Collected, a2600_edit::Edit},
    system::stopped,
};

const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: M6507,
    name: "6507",
    address_digits: 4,
    space: BUS,
    ram_start: 0x80,
}];
const SPACES: [(AddressSpace, &str); 6] = [
    (BUS, "6507 bus"),
    (RAM, "RIOT RAM"),
    (ROM, "Cartridge ROM banks"),
    (CART_RAM, "Cartridge RAM"),
    (TIA_WRITES, "TIA write shadow"),
    (RIOT, "RIOT registers"),
];
/// The TIA's write registers, and the RIOT's readable registers at `$0280`.
const TIA_REGISTERS: usize = 0x40;
const RIOT_REGISTERS: usize = 8;
const SOURCES: [(SourceId, &str); 2] = [(TIA, "TIA"), (M6507, "6507")];

/// The retained prefix of a field that a stop interrupted.
#[derive(Clone, Copy)]
pub(super) struct Partial {
    start: top_core::a2600::VideoStart,
    prefix: FieldPrefix,
}

/// The picture and the sound of one pass, for `Play` and for a stoppable run alike,
/// so that the two share one instantiation of the picture and sound loops. Rolling
/// back, which only a stoppable run does, forgets both. `live` hands the sound to
/// the host as it arrives and belongs to a run that never rolls back.
pub(super) struct Staged<'a, 'b> {
    pub(super) video: FieldWriter<'a>,
    pub(super) pcm: &'b mut Pcm,
    pub(super) live: Option<&'b mut dyn AudioSink>,
    /// The debug render's tag arena, indexed like the field's colour codes.
    /// `None` with the render off: nothing is tagged and the TIA takes the path
    /// it always took.
    pub(super) tags: Option<&'b mut [PixelCode]>,
    pub(super) pending: PendingTags,
}

/// The tags of the colour span that follows, as the TIA hands them over.
pub(super) struct PendingTags {
    tags: [PixelCode; 64],
    len: usize,
}

impl Default for PendingTags {
    fn default() -> Self {
        Self {
            tags: [PixelCode(0); 64],
            len: 0,
        }
    }
}

impl Staged<'_, '_> {
    /// Store the tags of the span just retained at the index of its colour codes.
    #[cold]
    #[inline(never)]
    fn pair_tags(&mut self, before: &FieldPrefix, n: usize) {
        let after = self.video.prefix();
        let kept = core::mem::take(&mut self.pending.len);
        let Some(tags) = self.tags.as_deref_mut() else {
            return;
        };
        // The arena has the same index as the colour codes the writer retained.
        if before.complete()
            && after.complete()
            && kept == n
            && after.codes() == before.codes() + n
            && let Some(dst) = tags.get_mut(before.codes()..after.codes())
        {
            dst.copy_from_slice(&self.pending.tags[..n]);
        }
    }
}

impl FrameSink for Staged<'_, '_> {
    fn wants_palette(&self) -> bool {
        self.tags.is_some()
    }

    fn palette_span(&mut self, codes: &[PixelCode]) {
        let n = codes.len().min(self.pending.tags.len());
        self.pending.tags[..n].copy_from_slice(&codes[..n]);
        // A span longer than the buffer cannot be paired, so it keeps no tags.
        self.pending.len = if n == codes.len() { n } else { 0 };
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        // One call into the writer, so that it inlines as it did before the tags.
        let before = self.tags.is_some().then(|| self.video.prefix());
        self.video.span(span, codes);
        if let Some(before) = before {
            self.pair_tags(&before, codes.len());
        }
    }

    fn pcm(&mut self, batch: top_core::av::PcmBatch<'_>) {
        if let Some(live) = &mut self.live {
            live.push(PcmBatch {
                first: batch.first,
                frames: batch.frames,
                rate: PCM_RATE,
            });
        }
        top_core::av::AudioSink::push(&mut *self.pcm, batch);
    }
}

// Rolling back needs no tag rollback: tags are written at the index of the colour
// codes they pair with, so a replayed pass overwrites the same slots.
impl Retain for Staged<'_, '_> {
    type Mark = (FieldPrefix, usize, bool);

    fn mark(&self) -> Self::Mark {
        (
            self.video.prefix(),
            self.pcm.frames.len(),
            self.pcm.complete,
        )
    }

    fn resume(&mut self, (prefix, frames, complete): Self::Mark) {
        self.video.resume(prefix);
        self.pcm.frames.truncate(frames);
        self.pcm.complete = complete;
    }
}

/// A profile row's label: the name, and the distance when the entry is not at it.
fn bounded_symbol(name: &str, offset: u32) -> String {
    let mut text = if offset == 0 {
        String::from(name)
    } else {
        format!("{name}+${offset:X}")
    };
    let mut end = text.len().min(MAX_PROFILE_SYMBOL_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

impl A2600Session {
    /// The names and source lines the program's sidecars gave, for the debugger.
    #[must_use]
    pub fn symbols(&self) -> &A2600Symbols {
        &self.debug.symbols
    }

    /// How the cartridge image is cut into banks: what a linked ELF file needs to
    /// say where its bytes are in the image. A tape has no cartridge image.
    #[must_use]
    pub fn image_layout(&self) -> top_probe::a2600::ImageLayout {
        top_probe::a2600::ImageLayout {
            image_len: u32::try_from(self.system.a2600_cartridge().rom().len()).unwrap_or(u32::MAX),
            bank_len: self.system.a2600_rom_bank_len(),
        }
    }

    /// Replace the program's names and source lines. They are display only: the
    /// machine never reads them, so nothing about a run changes. A step that is
    /// armed ends, since the lines it counted are gone, and so do the source-line
    /// breakpoints, which were bound to those lines.
    pub fn set_symbols(&mut self, symbols: A2600Symbols) {
        self.debug.symbols = symbols;
        self.debug.drop_source_rules();
        self.debug.cancel_step();
    }

    /// The handle that asks a running field to stop, from another thread.
    ///
    /// # Errors
    /// Refuses while an integrity claim is held.
    pub fn pause_handle(&self) -> Result<PauseHandle, DebugError> {
        self.admit()?;
        Ok(self.debug.pause_handle())
    }

    /// Enter or leave the debugger's side of the integrity gate. Opening the
    /// debugger leaves claims. Entering one drops every rule and step.
    ///
    /// # Errors
    /// Refuses a console that cannot hold the claim.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.claim.is_none() {
                // A claim is stock behaviour: the render is informed presentation.
                self.render = None;
                self.enter_integrity_claim(crate::IntegrityClaim::Hardcore)?;
            }
            self.debug.clear();
            self.partial = None;
        } else if self.claim.take().is_some() {
            self.cold_boot_invalidated = true;
        }
        Ok(())
    }

    pub(super) fn admit(&self) -> Result<(), DebugError> {
        if self.claim.is_some() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    /// A rule or a step is armed, or a stopped field waits to be finished.
    pub(super) fn debug_active(&self) -> bool {
        self.debug.armed() || self.partial.is_some()
    }

    /// Run one field, or up to the next stop, through the stoppable entry.
    #[allow(clippy::too_many_lines)] // One loop owns the retained prefix, the stops and the field end.
    pub(super) fn advance_debug(
        &mut self,
        ctl: RunControl,
        sink: &mut dyn AudioSink,
    ) -> RunOutcome {
        let origin = self
            .system
            .a2600_timing()
            .boundary()
            .map_or(0, |boundary| boundary.at);
        let ceiling = origin.saturating_add(MAX_FIELD_TICKS);
        let target = Time::md(ceiling);
        self.speculative |= ctl.phase == top_host_api::ExecutionPhase::Speculative;
        let (start, mut prefix) = if let Some(partial) = self.partial {
            (partial.start, Some(partial.prefix))
        } else {
            apply_cheats(&mut self.system, &self.cheats);
            self.reassert_freezes();
            self.digests = None;
            self.shown.info = None;
            self.pcm.first = self.system.a2600_audio().next_frame;
            self.pcm.frames.clear();
            self.pcm.complete = true;
            (self.system.a2600_video_start(), None)
        };
        loop {
            let from = self.system.cut();
            if self.debug.take_pause() {
                return RunOutcome::Stopped(stopped(from, target));
            }
            // A field ends by its ceiling at the latest. A run that cannot
            // advance would only repeat itself.
            if from.edge >= ceiling {
                self.partial = None;
                return RunOutcome::Stopped(stopped(from, target));
            }
            let horizon = Time::md(self.debug.horizon(&self.system, ceiling));
            let frame_step = self.debug.frame_step();
            self.debug.exec.stopping = true;
            self.debug.begin_pass(&self.system);
            self.debug.begin_run(from);
            let before = self.pcm.frames.len();
            let mut staged = Staged {
                video: FieldWriter::new(
                    &mut self.arenas.lines,
                    &mut self.arenas.spans,
                    &mut self.arenas.codes,
                ),
                pcm: &mut self.pcm,
                live: None,
                tags: self.render.as_mut().map(|render| &mut *render.tags),
                pending: PendingTags::default(),
            };
            if let Some(prefix) = prefix {
                staged.video.resume(prefix);
            }
            let FrameRun { outcome, end } = self.system.run_frame_stoppable_video(
                &mut self.debug.exec,
                horizon,
                &mut FrameWorkspace {
                    recovery: &mut self.recovery,
                    equality: &mut self.equality,
                },
                frame_step,
                Some(&mut staged),
            );
            let Staged { video, .. } = staged;
            let mark = video.prefix();
            let finished = end.is_some();
            let cut = self.system.cut();
            self.debug.end_pass(from, cut);
            self.debug.end_run(
                cut,
                matches!(outcome, Core::Reached(_) | Core::Stopped { .. }),
            );
            let mut stops = Vec::new();
            match outcome {
                Core::Reached(_) => {}
                Core::Stopped { stops: hits, .. } => {
                    self.debug.project(&self.system, hits, &mut stops);
                }
                Core::UnknownHardware { cut, evidence } => {
                    self.partial = None;
                    return RunOutcome::Stopped(StopReason {
                        device_errors: vec![DeviceFault {
                            source: SourceId(0),
                            code: 0,
                            diagnostics: vec![Diagnostic::Evidence(evidence)],
                        }],
                        ..stopped(cut, target)
                    });
                }
                Core::DeviceStopped { cut, errors, .. } => {
                    self.partial = None;
                    return RunOutcome::Stopped(crate::md::device_stop(cut, target, errors));
                }
                _ => {
                    self.partial = None;
                    return RunOutcome::Stopped(stopped(cut, target));
                }
            }
            // The sound the pass retained leaves for the host now, in order.
            let pcm = &self.pcm;
            if ctl.audio && pcm.complete && pcm.frames.len() > before {
                sink.push(PcmBatch {
                    first: pcm.first + before as u64,
                    frames: &pcm.frames[before..],
                    rate: PCM_RATE,
                });
            }
            if finished {
                let field = start.finish(&self.system, video);
                self.debug.finish_event_field(&field.info);
                let info = crate::project_info(field.info);
                let laid_out = self.grid.load(&field);
                if let Some(render) = &mut self.render {
                    render.load(&field);
                }
                self.grid_predicted = false;
                let vid2 = field.digest();
                self.complete_field(ctl, info, laid_out, vid2);
                self.partial = None;
                self.debug.field_done(&self.system, cut, &mut stops);
            } else {
                self.partial = Some(Partial {
                    start,
                    prefix: mark,
                });
                prefix = Some(mark);
                if let Some(stop) = self.debug.arrival(&self.system, from) {
                    stops.push(stop);
                }
            }
            if stops.is_empty() && !finished {
                continue;
            }
            let step_pending = self.debug.exec.obs.step.is_some();
            if stops.is_empty() && !self.debug.take_field_pause() {
                // The field ended with nothing to report. A step that crosses the
                // end goes on in the next field.
                return RunOutcome::FrameDone;
            }
            let mut reason = stopped(cut, target);
            reason.stops = stops;
            reason.step_pending = step_pending;
            reason.field_finalized = finished;
            return RunOutcome::Stopped(reason);
        }
    }
}

impl Probe for A2600Session {
    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &SPACES
    }

    fn beam(&self) -> Option<BeamPosition> {
        let timing = self.system.a2600_timing();
        Some(BeamPosition {
            frame: timing.boundary().map_or(0, |boundary| boundary.sequence),
            line: timing.raster(),
            clock: timing.position(),
            held: timing.held(),
        })
    }

    fn a2600_view(&self) -> Result<A2600Debug, DebugError> {
        self.admit()?;
        Ok(super::chips::capture(&self.system))
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            BUS => Some(0x1_0000),
            RAM => Some(0x80),
            ROM => Some(self.system.a2600_cartridge().rom().len() as u64),
            CART_RAM => Some(self.system.a2600_cart_ram().len() as u64).filter(|&len| len != 0),
            TIA_WRITES => Some(TIA_REGISTERS as u64),
            RIOT => Some(RIOT_REGISTERS as u64),
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        [RAM, CART_RAM]
            .into_iter()
            .filter(|&space| self.memory_len(space).is_some())
            .collect()
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.debug.armed() || self.debug.edit.has_freezes()
    }

    fn a2600_render(&self) -> Option<A2600RenderOptions> {
        Some(
            self.render
                .as_ref()
                .map_or(A2600RenderOptions::OFF, |r| r.options),
        )
    }

    fn set_a2600_render(&mut self, options: A2600RenderOptions) -> Result<(), DebugError> {
        if !options.enabled {
            self.render = None;
            return Ok(());
        }
        self.admit()?;
        let in_progress = self.partial.is_some();
        match &mut self.render {
            Some(render) => render.options = options,
            None => self.render = Some(Box::new(DebugRender::new(options, in_progress))),
        }
        Ok(())
    }

    fn a2600_render_frame(&self) -> Result<A2600RenderFrame, DebugError> {
        let render = self.render.as_ref().ok_or(DebugError::Unavailable)?;
        // After a prediction or a restore the grid is not the retained field's.
        if self.grid_predicted || self.shown.info.is_none() {
            return Err(DebugError::Unavailable);
        }
        render
            .frame(&self.grid, self.window())
            .ok_or(DebugError::Unavailable)
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug
            .exec
            .obs
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.clone()))
            .collect()
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.debug.rule_status(id)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debug.rule_hits()
    }

    fn a2600_events_tracking(&self) -> Option<bool> {
        Some(self.debug.events_on())
    }

    fn set_a2600_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.set_events(enabled);
        Ok(())
    }

    fn a2600_events_view(&self) -> Result<A2600EventsView, DebugError> {
        self.admit()?;
        if !self.debug.events_on() {
            return Err(DebugError::Unavailable);
        }
        Ok(self.debug.events_view(self.cut()))
    }

    fn clear_a2600_events(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        if !self.debug.events_on() {
            return Err(DebugError::Unavailable);
        }
        self.debug.restart_events();
        Ok(())
    }

    fn a2600_faults_tracking(&self) -> Option<bool> {
        Some(self.debug.faults_on())
    }

    fn set_a2600_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit()?;
        // The RAM rule needs the whole life of the RAM, so it starts only at power-on.
        let at_power_on = self.system.cut().edge == 0;
        let cart_ram = self.system.a2600_cart_ram().len();
        self.debug.set_faults(enabled, at_power_on, cart_ram);
        Ok(())
    }

    fn a2600_faults_view(&self) -> Result<A2600FaultsView, DebugError> {
        self.admit()?;
        self.debug.faults_view()
    }

    fn clear_a2600_faults(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.rearm_faults()
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit()?;
        self.debug.install(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit()?;
        self.debug.install(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit()?;
        if self.debug.exec.obs.step.is_some_and(|step| step.id == id) {
            self.debug.cancel_step();
            Ok(())
        } else if self.debug.drop_rule(id) {
            Ok(())
        } else {
            Err(DebugError::UnknownRule)
        }
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit()?;
        self.debug.arm_step(&self.system, unit)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit()?;
        self.debug.take_pause();
        self.debug.take_field_pause();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit()?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = start
            .checked_add(out.len())
            .ok_or(DebugError::InvalidTarget)?;
        match space {
            BUS => {
                if end > 0x1_0000 {
                    return Err(DebugError::InvalidTarget);
                }
                for (byte, at) in out.iter_mut().zip(start..end) {
                    // The 6507 decodes 13 address lines.
                    let at = u16::try_from(at & 0x1fff).expect("masked");
                    *byte = self.system.a2600_peek(at);
                }
            }
            RAM => {
                if end > 0x80 {
                    return Err(DebugError::InvalidTarget);
                }
                for (byte, at) in out.iter_mut().zip(start..end) {
                    *byte = self
                        .system
                        .a2600_peek(u16::try_from(0x80 + at).expect("small"));
                }
            }
            TIA_WRITES => {
                if end > TIA_REGISTERS {
                    return Err(DebugError::InvalidTarget);
                }
                // The shadow is the table of the last-writer tracker. Without it the
                // bytes are unknown.
                let mut bytes = Vec::with_capacity(out.len());
                for at in start..end {
                    bytes.push(self.debug.edit.shadow(at).ok_or(DebugError::Unavailable)?);
                }
                out.copy_from_slice(&bytes);
            }
            RIOT => {
                if end > RIOT_REGISTERS {
                    return Err(DebugError::InvalidTarget);
                }
                for (byte, at) in out.iter_mut().zip(start..end) {
                    *byte = self
                        .system
                        .a2600_peek(u16::try_from(0x280 + at).expect("small"));
                }
            }
            ROM | CART_RAM => {
                let bytes = if space == ROM {
                    self.system.a2600_cartridge().rom()
                } else {
                    self.system.a2600_cart_ram()
                };
                out.copy_from_slice(bytes.get(start..end).ok_or(DebugError::Unavailable)?);
            }
            _ => return Err(DebugError::Unsupported),
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit()?;
        if master != M6507 {
            return Err(DebugError::InvalidTarget);
        }
        let r = self.system.a2600_registers();
        let mut registers = Vec::new();
        let mut add = |name, bits, value: u64| registers.push(Register { name, bits, value });
        add("PC", 16, u64::from(r.pc));
        add("A", 8, u64::from(r.a));
        add("X", 8, u64::from(r.x));
        add("Y", 8, u64::from(r.y));
        add("S", 8, u64::from(r.s));
        add("P", 8, u64::from(r.p));
        Ok(registers)
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit()?;
        if master != M6507 {
            return Err(DebugError::InvalidTarget);
        }
        let pc = u32::from(self.system.a2600_registers().pc);
        let mut here = location(&self.system, pc);
        here.label = self.debug.name_at(&self.system, pc);
        Ok(here)
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit()?;
        if master != M6507 || pc > 0xffff {
            return Err(DebugError::InvalidTarget);
        }
        let mut at = u16::try_from(pc).expect("checked");
        let mut lines = Vec::new();
        for _ in 0..rows {
            let bytes: [u8; 3] = core::array::from_fn(|offset| {
                let offset = u16::try_from(offset).expect("three bytes");
                self.system.a2600_peek(at.wrapping_add(offset) & 0x1fff)
            });
            let row = mos6502::decode(at, &bytes).expect("three bytes hold any instruction");
            lines.push(ListingLine {
                pc: u32::from(at),
                bytes: row.bytes.to_vec(),
                label: self.debug.name_at(&self.system, u32::from(at)),
                text: row.text.clone(),
                target: row
                    .target
                    .and_then(|target| self.debug.name_at(&self.system, u32::from(target))),
            });
            at = at.wrapping_add(u16::try_from(row.bytes.len()).expect("at most three"));
        }
        Ok(lines)
    }

    fn symbol_at(&self, master: SourceId, pc: u32, bank: Option<u16>) -> Option<(String, u32)> {
        if master != M6507 {
            return None;
        }
        let image = bank.map(|bank| bank_image(&self.system, bank, pc));
        self.debug
            .symbols
            .resolve(pc, image)
            .map(|(name, offset)| (name.into(), offset))
    }

    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        let offset = u32::try_from(offset).ok()?;
        let named = |address, image| {
            self.debug
                .symbols
                .resolve(address, image)
                .map(|(name, distance)| (name.into(), distance))
        };
        if space == ROM {
            // A byte of the image is named by its image offset, in the window.
            named(0x1000, Some(offset))
        } else if space == BUS {
            self.debug.name_at(&self.system, offset)
        } else {
            None
        }
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        if master != M6507 || self.admit().is_err() {
            return None;
        }
        super::source::view(self, pc, interleaved)
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.debug.edit.tracking())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.set_tracking(enabled, self.system.cut());
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        Edit::writer_storage(space, address)
    }

    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.admit()?;
        self.debug.edit.last_writer(storage, offset)
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit()?;
        self.debug.edit.search_start(&self.system, request)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit()?;
        self.debug.edit.search_refine(&self.system, refinement)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit()?;
        self.debug.edit.search_page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.edit.search_clear();
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit()?;
        self.debug
            .edit
            .freeze_result(&self.system, revision, address)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.admit()?;
        if self
            .debug
            .edit
            .edit_memory(&mut self.system, space, address, bytes)?
        {
            self.mutated();
        }
        Ok(())
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.edit.undo_redo(&mut self.system, true)?;
        self.mutated();
        Ok(())
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.edit.undo_redo(&mut self.system, false)?;
        self.mutated();
        Ok(())
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.admit()
            .ok()
            .map(|()| self.debug.edit.transcript(&self.system))
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.admit()?;
        if self.debug.edit.poke_registers(&mut self.system, pokes)? {
            self.mutated();
        }
        Ok(())
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit()?;
        self.debug
            .edit
            .add_freeze(&self.system, space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.edit.remove_freeze(id)
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.debug.edit.freezes()
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        TraceCpuMask::M6507
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.debug.collected.trace_config()
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.collected.set_trace(
            &mut self.debug.exec.obs.collect,
            config,
            TraceCpuMask::M6507,
        )
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit()?;
        Ok(self.debug.collected.trace_view())
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.collected.clear_trace()
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        Collected::cdl(self.debug.exec.obs.collect.as_deref()).map(Cdl::config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.admit()?;
        let rom = self.system.a2600_cartridge().rom().len();
        let ram = self.system.a2600_cart_ram().len();
        self.debug
            .collected
            .set_cdl(&mut self.debug.exec.obs.collect, config, rom, ram)
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.admit()?;
        Collected::cdl(self.debug.exec.obs.collect.as_deref())
            .ok_or(DebugError::Unavailable)?
            .read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.admit()?;
        Ok(Collected::cdl(self.debug.exec.obs.collect.as_deref())
            .map_or_else(CdlSummary::default, Cdl::summary))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        self.debug
            .collected
            .clear_cdl(&mut self.debug.exec.obs.collect)
    }

    fn cdl_export_source(&self) -> Result<String, DebugError> {
        self.admit()?;
        let cdl = Collected::cdl(self.debug.exec.obs.collect.as_deref())
            .ok_or(DebugError::Unavailable)?;
        let image = self.system.a2600_cartridge().rom();
        // The logger's bits are the bits the exporter reads.
        let flags: Vec<u8> = cdl
            .read(ROM, 0, image.len())?
            .into_iter()
            .map(CdlFlags::bits)
            .collect();
        export_dasm(
            image,
            &flags,
            self.system.a2600_rom_bank_len(),
            &self.debug.symbols,
        )
        .map(|export| export.source)
        .map_err(|_| DebugError::InvalidTarget)
    }

    fn a2600_profiler_enabled(&self) -> Option<bool> {
        Some(self.debug.collected.profiler_enabled())
    }

    fn set_a2600_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit()?;
        self.debug
            .collected
            .set_profiler(&mut self.debug.exec.obs.collect, enabled);
        Ok(())
    }

    fn a2600_profiler_view(&self) -> Result<A2600ProfilerView, DebugError> {
        self.admit()?;
        let mut view = self.debug.collected.profiler_view()?;
        for function in &mut view.m6507.functions {
            function.symbol = self
                .symbol_at(M6507, function.entry.pc, function.entry.bank)
                .map(|(name, offset)| bounded_symbol(&name, offset));
        }
        Ok(view)
    }

    fn clear_a2600_profiler(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        self.debug
            .collected
            .clear_profiler(&mut self.debug.exec.obs.collect)
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.admit()?;
        self.debug.edit.clear_freezes();
        Ok(())
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

impl A2600Session {
    /// Debug-modified writes admitted since the session began. A nonzero count marks a
    /// run that no integrity claim can follow.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.debug.edit.outside_writes
    }

    /// The machine changed outside the guest's own execution, so no recording, cold-boot
    /// timeline or prediction describes it any more.
    fn leave_recorded_timeline(&mut self) {
        self.prediction = None;
        self.movie = None;
        self.port_movie = None;
        self.cold_boot_invalidated = true;
    }

    /// An admitted edit changed the machine between runs.
    fn mutated(&mut self) {
        self.debug.mutated();
        self.leave_recorded_timeline();
    }

    /// Put the frozen bytes back at a field start. The reassertion is part of a
    /// continuous run, so it cancels no step.
    pub(super) fn reassert_freezes(&mut self) {
        if self.debug.edit.has_freezes() && self.debug.edit.reassert_freezes(&mut self.system) {
            self.leave_recorded_timeline();
        }
    }

    pub(super) fn complete_field(
        &mut self,
        ctl: RunControl,
        info: top_host_api::FieldInfo,
        laid_out: bool,
        vid2: Option<u64>,
    ) {
        self.digests = vid2
            .zip(self.pcm.digest())
            .map(|(vid2, aud1)| FrameDigests { vid2, aud1 });
        if ctl.video {
            let qualified = laid_out && info.complete && info.aligned;
            self.present(info, qualified);
        }
        if ctl.phase == top_host_api::ExecutionPhase::Retained {
            self.confirm_eeprom();
        }
    }
}
