// SPDX-License-Identifier: MPL-2.0
//! The debugger of an Atari 2600 session: the armed run and the `Probe` view.
//!
//! An armed session runs each field through the stoppable core entry and keeps
//! the retained prefix of a stopped field (its picture and its sound) so that the
//! continuation completes the same field a run without stops would have produced.
//! With nothing armed and no stopped field the session runs `Play`, as before.
//! The rules and steps live in [`crate::debug::a2600`].

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::{
    RunOutcome as Core,
    a2600::{FrameRun, FrameWorkspace, MAX_FIELD_TICKS, Retain},
    av::{FieldPrefix, FieldWriter, FrameSink, PixelCode, Span},
};
use top_host_api::{
    A2600Debug, A2600RenderFrame, A2600RenderOptions, AddressSpace, AudioSink, BeamPosition,
    DebugCpu, DebugError, DeviceFault, Diagnostic, LastWriter, ListingLine, Location, PcmBatch,
    Probe, Register, Rule, RuleHit, RuleId, RuleStatus, RunControl, RunOutcome, SourceId, StepUnit,
    StopReason, Time,
};
use top_probe::mos6502;

use super::{A2600Session, FrameDigests, PCM_RATE, apply_cheats, render::DebugRender};
use crate::{
    PauseHandle, Pcm,
    debug::a2600::{BUS, CART_RAM, M6507, RAM, ROM, TIA, location},
    system::stopped,
};

const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: M6507,
    name: "6507",
    address_digits: 4,
    space: BUS,
    ram_start: 0x80,
}];
const SPACES: [(AddressSpace, &str); 4] = [
    (BUS, "6507 bus"),
    (RAM, "RIOT RAM"),
    (ROM, "Cartridge ROM banks"),
    (CART_RAM, "Cartridge RAM"),
];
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

impl A2600Session {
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
            _ => None,
        }
    }

    fn armed(&self) -> bool {
        self.debug.armed()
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
        Ok(location(
            &self.system,
            u32::from(self.system.a2600_registers().pc),
        ))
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
                label: None,
                text: row.text.clone(),
                target: None,
            });
            at = at.wrapping_add(u16::try_from(row.bytes.len()).expect("at most three"));
        }
        Ok(lines)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

impl A2600Session {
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
