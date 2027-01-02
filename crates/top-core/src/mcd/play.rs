// SPDX-License-Identifier: MPL-2.0
//! Mega CD line-slice Play scheduler and fast Sub 68000 runner.
//!
//! Main runs first to each scanline end (or an
//! earlier Sub timer deadline), then Sub and CD devices advance to the same cut.
//! Shared-resource writes and sensitive device reads trigger a forced early sync
//! so Sub sees the transition at the exact Main effect edge.
//!
//! Exact, Observed, Stepped, Counted, Audit and strict modes stay on the
//! fine-grained serial path in `mcd/mod.rs`.
//!
//! # Proved fast path for a Sub loop that waits
//!
//! Sub often waits in a loop that only reads: a flag in PRG-RAM that an
//! interrupt changes, or a communication register that Main changes. Between
//! two stops of a run nothing can change what such a loop reads: Main and the
//! interrupts of Sub act at a stop, and the cycles of Sub have a fixed length
//! there. When Sub comes back to the start of a loop with an equal CPU state
//! and every cycle since was a steady read (`SubPlayBus::repeat_stamp`),
//! `M68000::run_polling` adds the length of the whole iterations to the clock
//! and the cycle number. A write, an interrupt acknowledge, a CDC DMA to the
//! PRG-RAM and a read of any other device count as a change. The last
//! iteration before the stop always runs on the bus, because a write of Main
//! at the stop reaches the cycle that ends there.
//! `a_waiting_sub_loop_gives_the_states_of_the_serial_path` compares them.

#[path = "pac.rs"]
mod pac;
use alloc::boxed::Box;
use pac::pac_irq_deadline;
pub(super) use pac::{PacCache, join_pac_raster, pac_access};

use core::cmp::Ordering;
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, Observer,
    RecordPhase, SampleAt, Size, Stop, Timing, Transaction,
};
use top_m68000::Inputs;
use top_state::{MemBlock, Stateful};
use top_time::{DomainTimebase, DriveClock, Time, Timebase};

use super::{
    Boot, CLOCK, CdBios, CdConfig, CdMachine, CdPlayView, Crossing, Frame, FrameSource, MD,
    MediaFault, Stream, Unknown, Window, WordRamProfile, cdc, cdd,
    gate::{self, Gate, Port},
    graphics, pcm,
    sub::{self, IPL, Island, Lines, cd},
};
use crate::{
    Composition, Exec, Execution, MdMachine,
    profile::{Hooks, Stage},
};

/// One Mega Drive scanline in MD reference ticks (`3420 * 3`, both NTSC and PAL, H32 and H40).
const LINE_TICKS: u64 = 3420 * 3;

pub(crate) fn line_end(md_at: u64) -> u64 {
    ((md_at / LINE_TICKS) + 1).saturating_mul(LINE_TICKS)
}

fn main_poll_register(req: &CycleReq, address: u32) -> Option<u32> {
    let offset = address & 0x3e;
    (req.master == crate::MasterSlot::M68000 as u8
        && req.kind == CycleKind::Read
        && (0xa1_2000..=0xa1_20ff).contains(&address)
        && matches!(offset, 2 | 0x0e | 0x20..=0x2e))
    .then_some(offset)
}

#[derive(Clone, Copy)]
pub(super) struct CommPoll {
    register: u32,
    before: u64,
}

/// A checked prefix of Sub execution containing only private PRG reads.
struct SubReadAhead {
    retired: u64,
    until: u64,
    cpu: top_m68000::Scalars,
    cycle: Transaction,
    lines: Lines,
}

/// The disposition of a crossing lives for a whole slice, across any
/// number of MD exits. Only pending grants at slice entry and outer posts
/// force a Sub sync. An inline grant stays inline until the next slice.
pub(crate) struct PlaySlice {
    pub md_end: u64,
    pub cd_end: u64,
    pub cut: Time,
    forced: u8,
    previous_poll: Option<u32>,
    probed: bool,
    sub_ahead: Option<SubReadAhead>,
}

impl PlaySlice {
    pub(crate) fn next_sync(&self, cd: &CdPlayView<'_>) -> Option<u64> {
        (0..3)
            .filter(|&i| self.forced & (1 << i) != 0)
            .filter_map(|i| cd.crossings[i].cycle.pending_effect())
            .min()
    }

    pub(crate) fn grant_post(
        &mut self,
        cd: &mut CdPlayView<'_>,
        md: &MdMachine,
        t: &DomainTimebase,
        at: u64,
        window: &mut Window,
        post: (CycleReq, u32),
    ) {
        cd.grant_post(md, t, at, window, post);
        self.forced |= 1 << post.0.master;
    }
}

impl CdPlayView<'_> {
    pub(crate) const fn bios(&self) -> &CdBios {
        &self.config.bios
    }

    pub(crate) const fn boot(&self) -> Boot {
        self.config.boot
    }

    pub(crate) fn play_word_ram_ready(&self, address: u32) -> bool {
        self.config.boot.word_ram(address)
            && !self.c.gate.word.main_blocked()
            && self.c.gate.graphics.occupied_until().is_none()
            && self.config.word.refresh_busy <= 12
            && self.config.word.arbiter_period <= 4
    }

    #[inline]
    pub(crate) fn play_word_ram_access(&mut self, req: &CycleReq, address: u32) -> u32 {
        let local = CycleReq {
            addr: address,
            ..*req
        };
        let word = self
            .c
            .gate
            .word
            .access(Port::Main, &local, &mut self.c.word)
            .expect("Main-owned Word RAM access");
        if req.kind.is_write() {
            0
        } else if req.size == Size::Byte {
            u32::from(word.to_be_bytes()[(address & 1) as usize])
        } else {
            u32::from(word)
        }
    }

    /// Returns whether this Main-side CD crossing can be granted and resolved
    /// directly inside the MD window without forcing an early Sub sync.
    fn can_inline_crossing(&self, req: &CycleReq, address: u32) -> bool {
        // Keep rare Z80-bridged CD crossings on the outer sync path.
        if req.master == crate::MasterSlot::Z80 as u8 {
            return false;
        }
        if self.crossings[usize::from(req.master)].cycle.phase() != RecordPhase::Idle {
            return false;
        }
        if self.config.boot.word_ram(address) {
            return !self.c.gate.word.main_blocked()
                && self.c.gate.graphics.occupied_until().is_none();
        }
        if (0xa1_2000..=0xa1_20ff).contains(&address) {
            let offset = address & 0x3e;
            return match offset {
                // Main-only H-INT vector override (byte write errors with VectorLane).
                6 => !req.kind.is_write() || req.size == Size::Word,
                // Control reads without pending IRQ2 or unresolved bus request.
                0 => {
                    (self.c.gate.granted || !self.c.gate.requested)
                        && !self.c.gate.ifl2
                        && !req.kind.is_write()
                }
                // Main's command mailbox.
                0x10..=0x1e => !req.kind.is_write(),
                // Sub's flags and status and the Word RAM mode and owner can
                // change within a slice. Catch Sub up before reading them, as
                // for live CDC state or the stopwatch.
                // Other writes and reserved accesses also use the outer path.
                _ => false,
            };
        }
        // BIOS H-INT vector aperture ($000070..$000073 / $400070..$400073).
        if address & 0x20000 == 0 {
            return true;
        }
        // PRG RAM aperture: safe to inline only while Sub holds bus grant for an active request/reset.
        self.c.gate.granted && (self.c.gate.requested || !self.c.gate.released)
    }

    pub(crate) fn try_grant_inline(
        &mut self,
        req: CycleReq,
        address: u32,
        base: (Timing, u32),
    ) -> Option<Timing> {
        let before = if self.can_inline_crossing(&req, address) {
            None
        } else {
            let poll = self.poll?;
            if base.0.grant >= poll.before
                || main_poll_register(&req, address) != Some(poll.register)
                || self
                    .crossings
                    .iter()
                    .any(|c| c.cycle.phase() != RecordPhase::Idle)
            {
                return None;
            }
            Some(poll.before)
        };
        let time = DomainTimebase::with_drive(self.config.epoch, self.config.drive);
        self.grant::<true>(&time, req, address, base, before)
    }

    pub(crate) fn resolve_inline_effect(&mut self, master: usize, req: &CycleReq, at: u64) -> u16 {
        let crossing = self.crossings[master];
        debug_assert_eq!(crossing.cycle.req(), req);
        let local = CycleReq {
            addr: crossing.address,
            ..*crossing.cycle.req()
        };
        let value = match local.addr {
            0xa1_2000..=0xa1_20ff => {
                let offset = local.addr & 0x3e;
                let time = DomainTimebase::with_drive(self.config.epoch, self.config.drive);
                let edge = time
                    .align_after(&graphics::OSCILLATOR, Time::md(at))
                    .saturating_sub(1);
                self.c
                    .gate
                    .register(Port::Main, offset, &local, edge)
                    .expect("inline gate access cannot error")
            }
            address if self.config.boot.word_ram(address) => {
                let dma = local.master == crate::MasterSlot::MdVdpDma as u8;
                let value = crossing
                    .word
                    .access(Port::Main, &local, &mut self.c.word)
                    .expect("inline Word RAM access cannot error");
                if dma {
                    core::mem::replace(self.dma_latch, value)
                } else {
                    value
                }
            }
            address if address & 0x20000 == 0 => {
                if local.kind.is_write() {
                    0
                } else if address & 2 == 0 {
                    self.config.bios.word(0x70)
                } else {
                    self.c
                        .gate
                        .register(Port::Main, 6, &local, 0)
                        .expect("inline H-INT vector low read")
                }
            }
            _ => self
                .c
                .gate
                .prg(Port::Main, &local, &mut self.c.ram)
                .expect("inline PRG RAM access with granted bus"),
        };
        #[cfg(test)]
        crate::x32cd::differential::bus("main", at, &local, value.into());
        self.crossings[master] = Crossing::idle();
        value
    }
}

/// How far to take the stamp job. Both edges are exclusive.
#[derive(Clone, Copy)]
struct StampLimit {
    /// A beat in progress ends before this edge.
    effects: u64,
    /// A new beat asks for Word RAM before this edge.
    starts: u64,
    /// End of the Sub cycle that has Word RAM and is not in the cycle record.
    hold: Option<u64>,
}

impl StampLimit {
    const fn before(edge: u64) -> Self {
        Self {
            effects: edge,
            starts: edge,
            hold: None,
        }
    }

    /// Limit for a Sub cycle that can start at `at`. A beat that ends at `at`
    /// leaves Word RAM first. Sub then goes before a beat that asks at `at`,
    /// unless the board has the reverse rank.
    fn sub_request(at: u64, reverse: bool) -> Self {
        Self {
            effects: at.saturating_add(1),
            starts: at.saturating_add(u64::from(reverse)),
            hold: None,
        }
    }
}

/// Split-borrow view of all CD peripherals excluding `Island::cpu`, allowing
/// `SubPlayBus` to catch up CD devices directly inside `M68000::run`.
struct SubPeripherals<'a, const PAC: bool, O> {
    // Stamp beats may also retire inside an inline Sub access. Keep the
    // observer with the borrowed peripherals for the duration of this run.
    observer: Option<&'a mut O>,
    diagnostics: &'a mut crate::diagnostics::Ring,
    pac: &'a mut Option<crate::mld::Bridge>,
    pac_cache: &'a mut Option<Box<PacCache>>,
    md: &'a mut MdMachine,
    config: &'a CdConfig,
    frame_cache: &'a mut Option<(u32, Frame)>,
    cdc: &'a mut cdc::Cdc,
    buffer: &'a mut MemBlock,
    wave: &'a mut MemBlock,
    pcm: &'a mut pcm::Pcm,
    stream: &'a mut Stream,
    cdd: &'a mut cdd::Cdd,
    inserted: Option<u32>,
    ram: &'a mut MemBlock,
    word: &'a mut MemBlock,
    bram: &'a mut MemBlock,
    bram_generation: &'a mut u64,
    lines: &'a mut Lines,
    gate: &'a mut Gate,
    cycle: &'a mut Transaction,
}

impl<const PAC: bool, O: Observer> SubPeripherals<'_, PAC, O> {
    #[inline]
    fn access_prg(&mut self, req: &CycleReq) -> u32 {
        let word = self
            .gate
            .prg(Port::Sub, req, self.ram)
            .expect("Sub PRG RAM access");
        if req.size == Size::Byte {
            u32::from(word.to_be_bytes()[(req.addr & 1) as usize])
        } else {
            u32::from(word)
        }
    }

    fn drive_ipl(&mut self, t: &DomainTimebase, at: Time) {
        let level = self.gate.level();
        if self.lines.ipl.level != level {
            self.lines.ipl.drive(t, &IPL, level, at);
        }
    }

    fn drive_deadline(&self) -> Option<u64> {
        self.cdd
            .deadline()
            .into_iter()
            .chain(self.stream.next)
            .chain(self.stream.fade)
            .chain(self.cdc.valid_until)
            .min()
    }

    fn stamp_deadline(&self) -> Option<u64> {
        self.gate
            .graphics
            .deadline(self.gate.word.main_blocked(), self.config.word)
    }

    /// Next stamp step inside `limit`.
    fn next_stamp(&self, limit: StampLimit) -> Option<u64> {
        let end = if self.gate.graphics.occupied_until().is_some() {
            limit.effects
        } else {
            limit.starts
        };
        self.stamp_deadline().filter(|&edge| edge < end)
    }

    /// Edge at which the stamp job has to stop Sub. See [`stamp_stop`].
    fn stamp_stop(&self) -> Option<u64> {
        stamp_stop(self.gate, self.cdc, self.config.word)
    }

    /// Whether the Sub cycle in the record moves its data at `edge` in the
    /// memory that the CDC DMA writes.
    fn sub_takes(&self, edge: u64) -> bool {
        self.cycle.pending_effect() == Some(edge)
            && dma_shares(
                self.cdc.destination(),
                crate::mld::sub_address::<PAC>(self.cycle.req().addr),
            )
    }

    /// Make a CDC beat due at `edge` wait one Sub clock, because a Sub cycle
    /// moves its data at `address` there. Call it with the DMA caught up to
    /// `edge`, before the Sub data.
    fn yield_cdc_beat(&mut self, edge: u64, address: u32) {
        if self.cdc.grant == Some(edge) && dma_shares(self.cdc.destination(), address) {
            self.cdc.grant = edge.checked_add(4);
            if self.cdc.next == Some(edge) {
                self.cdc.next = edge.checked_add(4);
            }
        }
    }

    fn acquire_frame(&mut self, pos: u32) -> Result<(), MediaFault> {
        if self
            .frame_cache
            .as_ref()
            .is_none_or(|(frame, _)| *frame != pos)
        {
            let mut frame = Frame::default();
            self.config.media(self.inserted).read(pos, &mut frame)?;
            *self.frame_cache = Some((pos, frame));
        }
        Ok(())
    }

    fn advance_pcm_play(&mut self, limit_cd: u64) {
        if self.pcm.next >= limit_cd {
            return;
        }
        if self.pcm.quiescent() && self.md.pcm_input().quiescent() {
            let next = limit_cd.next_multiple_of(pcm::FRAME_EDGES);
            self.pcm.next = next;
            self.md
                .skip_silent_pcm_deferred(next - pcm::FRAME_EDGES, self.config.epoch);
            return;
        }
        while self.pcm.next < limit_cd {
            let edge = self.pcm.next;
            self.pcm.frame(self.wave);
            self.md
                .change_pcm_deferred(edge, self.config.epoch, self.pcm.held);
        }
    }

    fn advance_cdc_play(
        &mut self,
        t: &DomainTimebase,
        limit_cd: u64,
    ) -> Result<Option<u64>, (Time, crate::RunFault)> {
        let mut irq_edge = None;
        loop {
            let next = self.cdc.next.into_iter().chain(self.cdc.grant).min();
            let Some(edge) = next.filter(|&e| e < limit_cd) else {
                break;
            };
            if self.cdc.grant == Some(edge) {
                let dest = self.cdc.destination();
                match dest {
                    5 if self.gate.granted => {
                        let jump = limit_cd.next_multiple_of(4);
                        self.cdc.grant = Some(jump);
                        if self.cdc.next.is_some_and(|n| n < jump) {
                            self.cdc.next = Some(jump);
                        }
                        break;
                    }
                    7 if self.gate.word.dma_address(0).is_none() => {
                        let jump = limit_cd.next_multiple_of(4);
                        self.cdc.grant = Some(jump);
                        if self.cdc.next.is_some_and(|n| n < jump) {
                            self.cdc.next = Some(jump);
                        }
                        break;
                    }
                    7 if self.gate.graphics.occupied_until().is_some() => {
                        let end = self.gate.graphics.occupied_until().unwrap();
                        let jump = end.next_multiple_of(4).max(edge.saturating_add(4));
                        self.cdc.grant = Some(jump);
                        if self.cdc.next == Some(edge) {
                            self.cdc.next = Some(edge.saturating_add(4));
                        }
                        continue;
                    }
                    7 if self.config.word.select(edge) != edge => {
                        let jump = self
                            .config
                            .word
                            .select(edge)
                            .next_multiple_of(4)
                            .max(edge.saturating_add(4));
                        self.cdc.grant = Some(jump);
                        if self.cdc.next == Some(edge) {
                            self.cdc.next = Some(edge.saturating_add(4));
                        }
                        continue;
                    }
                    _ if self.sub_takes(edge) => {
                        self.cdc.grant = edge.checked_add(4);
                        if self.cdc.next == Some(edge) {
                            self.cdc.next = edge.checked_add(4);
                        }
                        continue;
                    }
                    _ => match self.cdc.commit() {
                        cdc::Beat::Prg(a, w) => {
                            assert!(self.ram.set16(a, w));
                        }
                        cdc::Beat::Word(a, w) => {
                            let p = self.gate.word.dma_address(a).unwrap();
                            assert!(self.word.set16(p, w));
                        }
                        cdc::Beat::Pcm(a, b) => {
                            let p = usize::from(self.pcm.bank) * 4096 + a;
                            assert!(self.wave.set(p, b));
                        }
                    },
                }
            }
            if self.cdc.next == Some(edge) {
                if self.cdc.grant.is_some() {
                    self.cdc.next = edge.checked_add(4);
                    continue;
                }
                self.drive_before_play(t, cd(edge))?;
                let was = self.cdc.irq();
                self.cdc.strobe(edge, self.buffer);
                if !was && self.cdc.irq() {
                    self.gate.latch_cdc_irq();
                    self.drive_ipl(t, cd(edge));
                    irq_edge = Some(edge);
                }
            }
        }
        Ok(irq_edge)
    }

    /// A Main cycle never delays a beat here. The job runs only while Sub owns
    /// Word RAM, and the cycle that gives it to Sub comes after the last Main
    /// access.
    fn advance_stamp_play(
        &mut self,
        t: &DomainTimebase,
        limit: StampLimit,
    ) -> Result<Option<u64>, (Time, crate::RunFault)> {
        let mut finished = None;
        while let Some(edge) = self.next_stamp(limit) {
            if self.gate.graphics.occupied_until() == Some(edge) {
                let result = graphics::effect_diagnostic(
                    &mut self.gate.graphics,
                    self.word,
                    self.gate.word.stamp_priority(),
                    false,
                    self.diagnostics,
                    self.observer.as_deref_mut(),
                )
                .map_err(|why| (cd(edge), why.into()))?;
                if result.finished {
                    self.gate.stamp_done();
                    self.drive_ipl(t, cd(edge));
                    finished = Some(edge);
                }
            } else {
                let address = crate::mld::sub_address::<PAC>(self.cycle.req().addr);
                let holder = limit
                    .hold
                    .or_else(|| {
                        self.cycle
                            .pending_effect()
                            .filter(|_| stamp_shares(address))
                    })
                    .filter(|&end| end > edge);
                self.gate
                    .graphics
                    .grant(edge, holder, false)
                    .map_err(|why| (cd(edge), why.into()))?;
            }
        }
        Ok(finished)
    }

    /// Advance CDC DMA up to `limit_cd` and Graphics Stamp up to `limit`.
    /// Interleaves them in edge order only when both target Word RAM concurrently.
    fn advance_cdc_and_stamp_play(
        &mut self,
        hooks: impl Hooks,
        t: &DomainTimebase,
        limit_cd: u64,
        limit: StampLimit,
    ) -> Result<Option<u64>, (Time, crate::RunFault)> {
        let both_word = self.cdc.destination() == 7
            && (self.cdc.next.is_some() || self.cdc.grant.is_some())
            && self.stamp_deadline().is_some();
        if !both_word {
            let cdc_irq = {
                let _drive = hooks.scope(Stage::CdDrive);
                self.advance_cdc_play(t, limit_cd)?
            };
            let _stamp = self
                .gate
                .graphics
                .active()
                .then(|| hooks.scope(Stage::CdStamp));
            let stamp_irq = self.advance_stamp_play(t, limit)?;
            return Ok(cdc_irq.into_iter().chain(stamp_irq).max());
        }
        let _stamp = hooks.scope(Stage::CdStamp);
        let mut irq_edge = None;
        loop {
            let cdc_next = self
                .cdc
                .next
                .into_iter()
                .chain(self.cdc.grant)
                .min()
                .filter(|&e| e < limit_cd);
            let stamp_next = self.next_stamp(limit);
            let Some(edge) = cdc_next.into_iter().chain(stamp_next).min() else {
                break;
            };
            // A beat that asks at `edge` also keeps the DMA off Word RAM when
            // `limit` leaves it for later.
            let stamp_due = self.stamp_deadline() == Some(edge);
            let step = StampLimit {
                effects: limit.effects.min(edge.saturating_add(1)),
                starts: limit.starts.min(edge.saturating_add(1)),
                ..limit
            };
            if stamp_next == Some(edge) && self.gate.graphics.occupied_until() == Some(edge) {
                let ends = StampLimit { starts: 0, ..step };
                if let Some(f) = self.advance_stamp_play(t, ends)? {
                    irq_edge = Some(f);
                }
            }
            if cdc_next == Some(edge) {
                // Step only this edge; if stamp is also due at `edge`, deny CDC beat.
                if self.cdc.grant == Some(edge) {
                    let denied = stamp_due
                        || self.sub_takes(edge)
                        || self.gate.graphics.occupied_until().is_some()
                        || self.gate.word.dma_address(0).is_none()
                        || self.config.word.select(edge) != edge;
                    if denied {
                        self.cdc.grant = edge.checked_add(4);
                    } else if let cdc::Beat::Word(a, w) = self.cdc.commit() {
                        let p = self.gate.word.dma_address(a).unwrap();
                        assert!(self.word.set16(p, w));
                    }
                }
                if self.cdc.next == Some(edge) {
                    if self.cdc.grant.is_some() {
                        self.cdc.next = edge.checked_add(4);
                    } else {
                        self.drive_before_play(t, cd(edge))?;
                        let was = self.cdc.irq();
                        self.cdc.strobe(edge, self.buffer);
                        if !was && self.cdc.irq() {
                            self.gate.latch_cdc_irq();
                            self.drive_ipl(t, cd(edge));
                            irq_edge = Some(edge);
                        }
                    }
                }
            }
            if stamp_next == Some(edge)
                && self.gate.graphics.occupied_until().is_none()
                && let Some(f) = self.advance_stamp_play(t, step)?
            {
                irq_edge = Some(f);
            }
        }
        Ok(irq_edge)
    }

    /// Advance RF5C164 PCM and CDC wave-RAM DMA in time order so PCM frames
    /// read DMA bytes written strictly before each frame edge.
    fn advance_pcm_and_cdc_wave_play(
        &mut self,
        t: &DomainTimebase,
        pcm_limit: u64,
        cdc_limit: u64,
    ) -> Result<Option<u64>, (Time, crate::RunFault)> {
        let wave_dma =
            self.cdc.destination() == 4 && (self.cdc.next.is_some() || self.cdc.grant.is_some());
        if wave_dma && !self.pcm.quiescent() {
            let mut irq_edge = None;
            while self.pcm.next < pcm_limit {
                let pcm_edge = self.pcm.next;
                let cdc_cut = pcm_edge.min(cdc_limit);
                if let Some(irq) = self.advance_cdc_play(t, cdc_cut)? {
                    irq_edge = Some(irq);
                }
                self.pcm.frame(self.wave);
                self.md
                    .change_pcm_deferred(pcm_edge, self.config.epoch, self.pcm.held);
            }
            if let Some(irq) = self.advance_cdc_play(t, cdc_limit)? {
                irq_edge = Some(irq);
            }
            return Ok(irq_edge);
        }
        let irq_edge = if wave_dma {
            self.advance_cdc_play(t, cdc_limit)?
        } else {
            None
        };
        self.advance_pcm_play(pcm_limit);
        Ok(irq_edge)
    }

    /// Catch up CDC DMA (with drive-before-strobe), PCM, Graphics Stamp, and
    /// remaining drive events in causal order.
    fn catch_up_devices_play(
        &mut self,
        hooks: impl Hooks,
        t: &DomainTimebase,
        pcm_limit: u64,
        cdc_limit: u64,
        osc_limit: u64,
        drive_cut: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        let wave_dma =
            self.cdc.destination() == 4 && (self.cdc.next.is_some() || self.cdc.grant.is_some());
        if wave_dma {
            {
                let _pcm = hooks.scope(Stage::Mix);
                self.advance_pcm_and_cdc_wave_play(t, pcm_limit, cdc_limit)?;
            }
            let _stamp = self
                .gate
                .graphics
                .active()
                .then(|| hooks.scope(Stage::CdStamp));
            self.advance_stamp_play(t, StampLimit::before(osc_limit))?;
        } else {
            self.advance_cdc_and_stamp_play(hooks, t, cdc_limit, StampLimit::before(osc_limit))?;
            let _pcm = hooks.scope(Stage::Mix);
            self.advance_pcm_play(pcm_limit);
        }
        let _drive = hooks.scope(Stage::CdDrive);
        self.drive_before_play(t, drive_cut)?;
        Ok(())
    }

    fn stream_tick_deferred(&mut self, edge: u64) -> Result<(), Unknown> {
        let raw = &self
            .frame_cache
            .as_ref()
            .expect("frame acquired before drive edge")
            .1
            .raw;
        let i = usize::from(self.stream.index);
        let (count, spacing) = if self.stream.audio {
            let code = self.stream.gain;
            let gain = i32::from(if code < 4 { code } else { code & !3 });
            let sample = core::array::from_fn(|ch| {
                let j = 4 * i + 2 * ch;
                let v = i32::from(i16::from_le_bytes([raw[j], raw[j + 1]]));
                i16::try_from(v * gain / 1024).expect("gain is at most unity")
            });
            self.stream.held = sample;
            self.md
                .change_cdda_deferred(edge, self.config.drive.0, sample);
            (588, DriveClock::SAMPLE_EDGES)
        } else {
            self.cdc.check_mode(i, raw[15])?;
            let was = self.cdc.irq();
            self.cdc.incoming(i, raw, self.buffer, edge);
            if matches!(i, 0 | 2351) && self.diagnostics.enabled() {
                self.cdc
                    .diagnostic_sector(self.diagnostics, i, self.stream.pos, raw);
            }
            if !was && self.cdc.irq() {
                self.gate.drive_irq |= 32;
            }
            (2352, DriveClock::SAMPLE_EDGES / 4)
        };
        self.stream.index += 1;
        self.stream.next = if self.stream.index < count {
            edge.checked_add(spacing)
        } else {
            None
        };
        Ok(())
    }

    fn drive_before_play(
        &mut self,
        t: &DomainTimebase,
        cut: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        if PAC {
            return self.drive_pac(t, cut);
        }
        while let Some(edge) = self.drive_deadline() {
            if self.config.drive.compare(edge, *t, cut) != Ordering::Less {
                break;
            }
            let delivery = (self.cdd.deadline() == Some(edge))
                .then(|| self.cdd.delivery(self.config.media(self.inserted)))
                .flatten();
            let needed = if self.stream.next == Some(edge) {
                Some(self.stream.pos)
            } else {
                delivery
            };
            if let Some(pos) = needed {
                self.acquire_frame(pos)
                    .map_err(|fault| (Time::drive(edge), crate::RunFault::Media(fault)))?;
            }
            if self.cdc.valid_until == Some(edge) {
                self.cdc.expire();
            }
            if self.stream.next == Some(edge) {
                self.stream_tick_deferred(edge)
                    .map_err(|why| (Time::drive(edge), why.into()))?;
            }
            if self.stream.fade == Some(edge) {
                let current = self.stream.gain;
                let target = self.cdd.gain_target;
                self.stream.gain = match current.cmp(&target) {
                    Ordering::Less => current + 1,
                    Ordering::Greater => current - 1,
                    Ordering::Equal => current,
                };
                self.stream.fade = if self.stream.gain == target {
                    None
                } else {
                    edge.checked_add(DriveClock::SAMPLE_EDGES)
                };
            }
            if self.cdd.deadline() != Some(edge) {
                continue;
            }
            if let Some(pos) = delivery {
                self.acquire_frame(pos)
                    .map_err(|fault| (Time::drive(edge), crate::RunFault::Media(fault)))?;
                let sector = &self.frame_cache.as_ref().expect("acquired delivery").1;
                self.gate.publish_subcode(&sector.subcode);
                self.stream.pos = pos;
                self.stream.next = Some(edge);
                self.stream.index = 0;
            }
            let irq = self
                .cdd
                .tick_diagnostic(self.config.media(self.inserted), self.diagnostics)
                .map_err(|why| (Time::drive(edge), why.into()))?;
            if delivery.is_some() {
                self.stream.audio = self.cdd.audio;
            }
            if !self.cdd.audio && self.stream.held != [0; 2] {
                self.stream.held = [0; 2];
                self.md
                    .change_cdda_deferred(edge, self.config.drive.0, [0; 2]);
            }
            if self.stream.audio && !self.cdd.audio || matches!(self.cdd.state, 5 | 9 | 11) {
                self.stream.next = None;
            }
            self.gate.drive_irq |= u8::from(irq) << 4;
        }
        Ok(())
    }
}

impl CdMachine {
    /// Entry point for unobserved, non-strict Play mode using line-slice scheduling.
    pub(super) fn advance_play<const PAC: bool, X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        md_at: u64,
        target: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        self.publish_pending_cdda(exec);
        let (md, mut cd) = self.split_port();
        cd.advance_slices::<PAC, crate::md::ConsoleSlot, _>(
            md,
            exec,
            md_at,
            target,
            |md, exec, from, limit, _, port| {
                let mut cursor = from;
                exec.fault_window(from, limit, |exec, start| {
                    cursor = md.run_cd::<_, true, PAC>(exec, start, port);
                });
                cursor
            },
        )
    }
}

impl CdPlayView<'_> {
    /// One CD slice owns the crossing dispositions and the receipt window
    /// across all MD returns, including X-only changes on the combined board.
    pub(crate) fn advance_slices<const PAC: bool, S: crate::md::SlotSide, X: Exec>(
        &mut self,
        md: &mut MdMachine,
        exec: &mut Execution<'_, X>,
        mut md_at: u64,
        target: Time,
        mut run: impl FnMut(
            &mut MdMachine,
            &mut Execution<'_, X>,
            u64,
            u64,
            u64,
            crate::md::CdPort<'_, '_, true>,
        ) -> u64,
    ) -> Result<(), (Time, crate::RunFault)> {
        let hooks = exec.exec.hooks();
        let _scheduler = hooks.scope(Stage::Scheduler);
        let t = self.config.timebase();
        let cd_limit = t.align_up(&CLOCK, target);
        let mut window = Window::default();
        loop {
            if md_at >= exec.target && *self.next_sub >= cd_limit {
                break;
            }
            let mut slice = self.next_play_slice(&t, md_at, exec.target, cd_limit, target);

            // Phase 1: Main (MD island) runs first to `md_end` with deferred CD audio mixing.
            md.set_defer_cd_mix(true);
            // Re-enter with the same slice after any post. An effect tied
            // to the exclusive end stays pending until the next slice.
            let main_res = loop {
                if md_at >= slice.md_end {
                    break Ok(());
                }
                let sync = slice.next_sync(self);
                if sync == Some(md_at) {
                    if let Err(fault) =
                        self.resolve_due::<PAC, _>(md, exec, &t, md_at, &mut slice, &mut window)
                    {
                        break Err(fault);
                    }
                    if S::ADDS_MASTERS {
                        // Forced Sub execution may have armed or cancelled
                        // the timer. Refresh only the bounds, never promote
                        // inline grants or discard receipts on re-entry.
                        (slice.md_end, slice.cd_end, slice.cut) =
                            self.slice_bounds(&t, md_at, exec.target, cd_limit, target);
                    }
                    continue;
                }
                let limit = sync.map_or(slice.md_end, |eff| eff.min(slice.md_end));
                md_at = run(
                    md,
                    exec,
                    md_at,
                    limit,
                    slice.md_end,
                    crate::md::CdPort {
                        window: &mut window,
                        cd: self,
                    },
                );
                if exec.device_stop.is_some() {
                    break Ok(());
                }
                if let Some(post) = window.post.take() {
                    slice.grant_post(self, md, &t, md_at, &mut window, post);
                }
            };
            md.set_defer_cd_mix(false);
            self.poll = None;
            main_res?;
            if exec.device_stop.is_some() {
                // A render fault stops this pass before the PAC audio join.
                md.flush_cd_audio(hooks);
                break;
            }

            // Phase 2: Sub 68000 and CD devices advance to the same cut.
            self.finish_sub_read_ahead(hooks, &t, slice.sub_ahead.take(), slice.cd_end);
            self.run_sub_and_devices_to::<PAC, _>(md, exec, &t, slice.cd_end, slice.cut)?;

            if PAC {
                self.join_raster(md, &t, slice.cut);
            }
            // In 32X CD the window ends with the X tail at md_end. PWM
            // never publishes past the MD sound cursor, so this drains
            // every queued pulse exactly once, including a sample-free tail.
            md.flush_cd_audio(hooks);
        }

        if exec.device_stop.is_none() {
            self.finish_play::<PAC, _>(md, hooks, &t, target, exec.exec.observer())?;
            if PAC {
                self.join_raster(md, &t, target);
            }
            md.flush_cd_audio(hooks);
        }
        Ok(())
    }
}

impl CdPlayView<'_> {
    pub(super) fn join_raster(&mut self, md: &mut MdMachine, t: &DomainTimebase, cut: Time) {
        // The cut is exclusive. No staged LD event survives a successful
        // join. Tied future changes remain on the device schedules.
        let changes = &mut self.c.pac_cache.get_or_insert_with(Box::default).audio;
        debug_assert!(
            changes
                .windows(2)
                .all(|pair| !t.cmp(pair[0].0, pair[1].0).is_gt())
        );
        md.join_ld_audio(
            &mut self.c.pac.as_mut().unwrap().sound.inputs,
            self.config.drive.0,
            changes.drain(..).map(|(at, levels)| {
                let epoch = self.config.epoch_at(at).expect("live PAC audio edge");
                (at.edge, epoch, levels)
            }),
        );
        join_pac_raster(
            self.c.pac.as_mut().unwrap(),
            &mut self.c.pac_cache,
            &self.config.sides,
            md,
            t,
            cut,
        );
    }

    pub(crate) fn finish_play<const PAC: bool, O: Observer>(
        &mut self,
        md: &mut MdMachine,
        hooks: impl Hooks,
        t: &DomainTimebase,
        target: Time,
        observer: Option<&mut O>,
    ) -> Result<(), (Time, crate::RunFault)> {
        // Reconcile any drive or stamp deadlines strictly before `target`.
        let (_, mut periph) = self.split_sub::<PAC, _>(md, observer);
        {
            let _drive = hooks.scope(Stage::CdDrive);
            periph.drive_before_play(t, target)?;
        }
        let osc_limit = t.align_up(&graphics::OSCILLATOR, target);
        {
            let _stamp = periph
                .gate
                .graphics
                .active()
                .then(|| hooks.scope(Stage::CdStamp));
            periph.advance_stamp_play(t, StampLimit::before(osc_limit))?;
        }
        Ok(())
    }

    fn split_sub<'a, const PAC: bool, O>(
        &'a mut self,
        md: &'a mut MdMachine,
        observer: Option<&'a mut O>,
    ) -> (&'a mut top_m68000::M68000, SubPeripherals<'a, PAC, O>) {
        let Island {
            diagnostics,
            cpu,
            pac,
            pac_cache,
            cdc,
            buffer,
            wave,
            pcm,
            stream,
            cdd,
            inserted,
            ram,
            word,
            bram,
            bram_generation,
            lines,
            gate,
            cycle,
        } = &mut *self.c;
        (
            cpu,
            SubPeripherals {
                observer,
                diagnostics,
                md,
                pac,
                pac_cache,
                config: self.config,
                frame_cache: self.frame_cache,
                cdc,
                buffer,
                wave,
                pcm,
                stream,
                cdd,
                inserted: *inserted,
                ram,
                word,
                bram,
                bram_generation,
                lines,
                gate,
                cycle,
            },
        )
    }

    pub(crate) fn next_play_slice(
        &self,
        t: &DomainTimebase,
        md_at: u64,
        exec_target: u64,
        cd_limit: u64,
        target: Time,
    ) -> PlaySlice {
        let mut forced = 0;
        for (i, cross) in self.crossings.iter().enumerate() {
            if cross.cycle.pending_effect().is_some() {
                forced |= 1 << i;
            }
        }
        let (md_end, cd_end, cut) = self.slice_bounds(t, md_at, exec_target, cd_limit, target);
        PlaySlice {
            md_end,
            cd_end,
            cut,
            forced,
            previous_poll: None,
            probed: false,
            sub_ahead: None,
        }
    }

    fn slice_bounds(
        &self,
        t: &DomainTimebase,
        md_at: u64,
        exec_target: u64,
        cd_limit: u64,
        target: Time,
    ) -> (u64, u64, Time) {
        if md_at >= exec_target {
            return (exec_target, cd_limit, target);
        }
        let mut md_end = line_end(md_at).min(exec_target);
        let (mut cd_end, mut slice_cut) = if md_end == exec_target {
            (cd_limit, target)
        } else {
            let cut = Time::md(md_end);
            (t.align_up(&CLOCK, cut).min(cd_limit), cut)
        };
        // A running Sub timer cuts the line short when it expires inside this slice.
        if let Some(timer_cd) = self.c.gate.deadline()
            && timer_cd > *self.next_sub
            && timer_cd < cd_end
        {
            let timer_md = t.align_up(&MD, cd(timer_cd));
            if timer_md >= md_at && timer_md <= md_end {
                md_end = timer_md;
                cd_end = timer_cd;
                slice_cut = cd(timer_cd);
            }
        }
        (md_end, cd_end, slice_cut)
    }

    /// Settle the entire due group before another start. A coincident Sub
    /// sample sees the old drive if any request in the group writes.
    pub(crate) fn resolve_due<const PAC: bool, X: Exec>(
        &mut self,
        md: &mut MdMachine,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        at: u64,
        slice: &mut PlaySlice,
        window: &mut Window,
    ) -> Result<(), (Time, crate::RunFault)> {
        let md_time = Time::md(at);
        let has_write = (0..3).any(|i| {
            slice.forced & (1 << i) != 0
                && self.crossings[i].cycle.pending_effect() == Some(at)
                && self.crossings[i].cycle.req().kind.is_write()
        });
        // A Sub receiver samples Main writes strictly after their drive edge.
        // Cap the strict successor at the exclusive slice end so a tied
        // Sub edge remains pending for the next slice.
        let sync_cd = if has_write {
            t.align_after(&CLOCK, md_time)
        } else {
            t.align_up(&CLOCK, md_time)
        }
        .min(slice.cd_end);
        self.poll = None;
        if !PAC {
            let main_slot = crate::MasterSlot::M68000 as usize;
            let register = if slice.forced == 1 << main_slot {
                let main = self.crossings[main_slot];
                main_poll_register(main.cycle.req(), main.address)
            } else {
                None
            };
            if !slice.probed
                && let Some(register) = register
                && slice.previous_poll == Some(register)
            {
                // Starting at the previous sample also excludes same-value writes.
                slice.probed = true;
                let (before, ahead) = self.comm_poll_bound(md, t, slice, exec.exec.hooks());
                if at < before {
                    self.poll = Some(CommPoll { register, before });
                    slice.sub_ahead = ahead;
                }
            }
            slice.previous_poll = register;
        }
        // Forced early sync: catch Sub + CD devices up to Main's effect edge.
        if self.poll.is_none() {
            self.finish_sub_read_ahead(exec.exec.hooks(), t, slice.sub_ahead.take(), sync_cd);
            self.run_sub_and_devices_to::<PAC, _>(md, exec, t, sync_cd, md_time)?;
        }

        let owned_before = self.c.gate.word.main_blocked();
        let edge = t
            .align_after(&graphics::OSCILLATOR, md_time)
            .saturating_sub(1);
        for write in [false, true] {
            for i in 0..3 {
                if slice.forced & (1 << i) == 0 {
                    continue;
                }
                let cross = self.crossings[i];
                let req = *cross.cycle.req();
                if cross.cycle.pending_effect() != Some(at) || req.kind.is_write() != write {
                    continue;
                }
                let value = self
                    .main_effect::<PAC>(cross, edge, false)
                    .map_err(|why| (md_time, why.into()))?;
                #[cfg(test)]
                {
                    if req.addr == 0xa1_2020 && self.poll.is_none() {
                        crate::x32cd::differential::record(
                            "sync",
                            *self.next_sub,
                            req.addr,
                            u32::from(self.c.gate.level()),
                        );
                    }
                    crate::x32cd::differential::bus("main", at, &req, value.into());
                }
                window.effects[i] = Some((req, value));
                self.crossings[i] = Crossing::idle();
                slice.forced &= !(1 << i);
            }
        }
        self.finish_crossings::<PAC>(t, md_time, owned_before, true)
    }

    /// Earliest MD edge where a Sub write could change a repeated read of
    /// COMM or of the Word RAM status.
    /// The lookahead executes only private reads, stops before any other bus
    /// request, and saves the resulting private prefix only at a normal bound.
    fn comm_poll_bound(
        &mut self,
        md: &mut MdMachine,
        t: &DomainTimebase,
        slice: &PlaySlice,
        hooks: impl Hooks,
    ) -> (u64, Option<SubReadAhead>) {
        let cur = *self.next_sub;
        let end_md = slice.md_end;
        // The drive's own edge can precede its aligned Sub interrupt edge.
        let end_md = self.c.cdd.deadline().map_or(end_md, |edge| {
            end_md.min(t.align_up(&MD, Time::drive(edge)))
        });
        let end = t.align_up(&CLOCK, Time::md(end_md)).min(slice.cd_end);
        let c = &self.c;
        if c.gate.graphics.active()
            || c.cdc.next.is_some()
            || c.cdc.grant.is_some()
            || c.stream.next.is_some()
            || c.stream.fade.is_some()
            || c.gate.drive_irq != 0
            || c.gate.deadline().is_some_and(|at| at <= cur)
            || self
                .next_drive_irq_cd::<false>(t)
                .is_some_and(|at| at <= cur)
        {
            return (0, None);
        }
        let bound = self.next_sub_event_cd::<false>(t, cur, end);
        if cur >= bound {
            return (0, None);
        }
        if c.can_skip() {
            return (t.align_up(&MD, cd(bound)).min(end_md), None);
        }
        let level = c.gate.level();
        let lines = c.lines;
        if !c.gate.released
            || c.gate.requested
            || c.gate.granted
            || lines.awaiting_release
            || lines.stopped
            || lines.reset.level != 0
            || lines.decided != lines.reset.edge_id
            || lines.ipl.level != level
            || lines.ipl.taps[0] != level
            || lines.ipl.seen != level
        {
            return (0, None);
        }

        let cycle = c.cycle;
        if cycle.phase() != RecordPhase::Idle && !sub_prg_read(cycle.req()) {
            return (0, None);
        }
        let inputs = Inputs {
            reset: lines.reset,
            ipl: lines.ipl.sample(t, &IPL, cur),
        };
        let saved = c.cpu_image();
        let (cpu, mut periph) = self.split_sub::<false, crate::Silent>(md, None);
        if let Some(effect) = cycle.pending_effect() {
            if effect >= bound {
                return (t.align_up(&MD, cd(bound)).min(end_md), None);
            }
            let data = periph.access_prg(cycle.req());
            assert!(periph.cycle.apply_effect(data, CycleStatus::Ok));
        }
        let mut port = SubPlayBus::<false, true, _, _> {
            hooks,
            retired: 0,
            changes: 0,
            periph,
            t: *t,
            floor: cur,
            bound,
            held: false,
            error: None,
        };
        let stop = cpu.run(
            &mut port,
            &inputs,
            Limit {
                until: bound,
                steps: u32::MAX,
            },
        );
        let ahead = (stop == Stop::Bound && port.bound == bound).then(|| {
            let mut image = saved;
            cpu.save_scalars(&mut image);
            SubReadAhead {
                retired: port.retired,
                until: bound,
                cpu: image,
                cycle: *port.periph.cycle,
                lines: *port.periph.lines,
            }
        });
        cpu.load_scalars(&saved);
        *port.periph.cycle = cycle;
        *port.periph.lines = lines;
        (t.align_up(&MD, cd(port.bound)).min(end_md), ahead)
    }

    fn finish_sub_read_ahead(
        &mut self,
        hooks: impl Hooks,
        t: &DomainTimebase,
        ahead: Option<SubReadAhead>,
        target: u64,
    ) {
        // A Main effect before the end of the proof can redirect Sub. Keep the
        // original state in that case and catch up to the effect normally.
        if let Some(ahead) = ahead
            && ahead.until <= target
        {
            hooks.work(Stage::Sub68000, ahead.retired);
            self.c.cpu.load_scalars(&ahead.cpu);
            self.c.cycle = ahead.cycle;
            self.c.lines = ahead.lines;
            self.c.lines.ipl.advance(t, &IPL, cd(ahead.until - 4));
            self.c.drive_ipl(t, cd(ahead.until));
            *self.next_sub = ahead.until;
        }
    }

    /// Advance Sub 68000 and all CD-side devices (drive/CDD, CDC, PCM, timer, stamp)
    /// up to `(target_cd, target_cut)`.
    #[allow(clippy::too_many_lines)] // Ordered Sub + CD device catch-up state machine.
    pub(crate) fn run_sub_and_devices_to<const PAC: bool, X: Exec>(
        &mut self,
        md: &mut MdMachine,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        target_cd: u64,
        target_cut: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        let hooks = exec.exec.hooks();
        let osc_limit = t.align_up(&graphics::OSCILLATOR, target_cut);
        loop {
            let cur = *self.next_sub;
            if cur >= target_cd {
                break;
            }

            // Deliver any drive IRQ events strictly before `cur`.
            if self.next_drive_irq_cd::<PAC>(t).is_some_and(|e| e <= cur) {
                let _drive = hooks.scope(Stage::CdDrive);
                let (_, mut periph) = self.split_sub::<PAC, crate::Silent>(md, None);
                periph.drive_before_play(t, cd(cur))?;
            }

            // Resolve a pending Sub bus cycle whose effect is due at `cur`.
            if self.c.cycle.pending_effect() == Some(cur) {
                self.catch_up_for_sub_cycle_effect::<PAC, _>(md, t, cur, exec.exec.observer())?;
                let req = *self.c.cycle.req();
                let cdda_before = self.c.stream.held;
                let pcm_before = self.c.pcm.held;
                let owned_before = self.c.gate.word.main_blocked();
                let sub_rank = crate::Md::master_rank(md, sub::SUB);
                self.c
                    .effect::<PAC, _>(exec, cur, false, sub_rank, self.config)
                    .map_err(|why| (cd(cur), why.into()))?;
                count_host_read::<PAC>(hooks, &req);
                #[cfg(test)]
                {
                    let mut cycle = self.c.cycle;
                    if let Some(result) = cycle.retire() {
                        crate::x32cd::differential::bus(
                            "sub",
                            cur,
                            self.c.cycle.req(),
                            result.data,
                        );
                    }
                }
                if !owned_before && self.c.gate.word.main_blocked() {
                    self.c.gate.graphics.release(cur);
                }
                if self.c.stream.held != cdda_before {
                    md.change_cdda_deferred(cur, self.config.epoch, self.c.stream.held);
                }
                if self.c.pcm.held != pcm_before {
                    md.change_pcm_deferred(cur, self.config.epoch, self.c.pcm.held);
                }
            }

            // Advance active Graphics Stamp (and concurrent Word RAM CDC DMA) up to `cur`
            // so stamp completion IRQ1 is driven before Sub samples IPL at `cur`. This comes
            // after the Sub data at `cur`. A beat that asks at `cur` waits for the Sub request.
            if self.c.gate.graphics.active() {
                let limit = StampLimit::sub_request(cur, md.reverse_rank());
                let step_cd = cur.saturating_add(4).min(target_cd);
                let (_, mut periph) = self.split_sub::<PAC, _>(md, exec.exec.observer());
                periph.advance_cdc_and_stamp_play(hooks, t, step_cd, limit)?;
            }

            // Commit any CDC DMA beat due at or before `cur` if DTEI could fire now.
            if self.c.cdc.dtei_irq_edge().is_some_and(|e| e <= cur) {
                let step_cd = cur.saturating_add(4).min(target_cd);
                let (_, mut periph) = self.split_sub::<PAC, crate::Silent>(md, None);
                if periph.cdc.destination() == 4 {
                    let _pcm = hooks.scope(Stage::Mix);
                    periph.advance_pcm_and_cdc_wave_play(t, step_cd, step_cd)?;
                } else {
                    let _drive = hooks.scope(Stage::CdDrive);
                    periph.advance_cdc_play(t, step_cd)?;
                }
            }

            // Tick gate-array timer and drive IRQ latches at `cur`.
            #[cfg(test)]
            let expires = self.c.gate.deadline() == Some(cur);
            self.c.gate.tick(cur);
            #[cfg(test)]
            if expires {
                crate::x32cd::differential::record("timer", cur, 0, self.c.gate.level().into());
            }
            self.c.drive_ipl(t, cd(cur));

            // Update Sub bus grant and reset pins at `cur`.
            let asserted = u8::from(!self.c.gate.released);
            let wants_bus = self.c.gate.requested || asserted != 0;
            if !wants_bus {
                self.c.gate.granted = false;
            } else if !self.c.lines.stopped && self.c.cycle.phase() != RecordPhase::Granted {
                self.c.gate.granted = true;
            }
            let reset = &mut self.c.lines.reset;
            if asserted != reset.level {
                reset.level = asserted;
                if asserted == 0 {
                    reset.released = Some(cur);
                } else {
                    reset.edge_id += 1;
                    reset.since = cur;
                    reset.released = None;
                }
            }

            // Compute next internal CD deadline inside `(cur, target_cd]` that can wake or interrupt Sub.
            let next_event = self.next_sub_event_cd::<PAC>(t, cur, target_cd);

            // Fast skip cases when Sub cannot execute instructions in `[cur, next_event)`.
            let phase = self.c.cycle.phase();
            let pending_eff = self.c.cycle.pending_effect();
            if phase == RecordPhase::Granted && self.c.cycle.timing().end.is_none() {
                // Check whether Word RAM ownership changed outside `main_effect` (e.g. test hook).
                if !self
                    .c
                    .gate
                    .word
                    .sub_wait(crate::mld::sub_address::<PAC>(self.c.cycle.req().addr))
                {
                    self.wake_word::<PAC>(t, cd(cur))?;
                    continue;
                }
                // Stalled on 2M Word RAM while Main owns it: cannot move until Main writes DMNA.
                self.c.lines.ipl.advance(t, &IPL, cd(next_event - 4));
                *self.next_sub = next_event;
                continue;
            }
            if let Some(eff) = pending_eff
                && eff > cur
            {
                // Waiting for a granted bus cycle's effect edge.
                let jump = eff.min(next_event);
                if self.c.cpu.held_in_reset() {
                    self.c.skip(t, jump - 4);
                } else {
                    self.c.lines.ipl.advance(t, &IPL, cd(jump - 4));
                }
                *self.next_sub = jump;
                continue;
            }
            let ipl_settled = self.c.lines.ipl.seen == self.c.gate.level()
                && self.c.lines.ipl.taps[0] == self.c.gate.level()
                && self.c.lines.ipl.level == self.c.gate.level();
            let reset_settled = self.c.lines.decided == self.c.lines.reset.edge_id;

            if !self.c.gate.released
                && self.c.cpu.held_in_reset()
                && reset_settled
                && ipl_settled
                && phase == RecordPhase::Idle
            {
                // Held in reset: skip straight to `next_event`.
                self.c.skip(t, next_event - 4);
                *self.next_sub = next_event;
                continue;
            }
            if self.c.gate.granted && reset_settled && ipl_settled && phase == RecordPhase::Idle {
                // Bus granted to Main (`SBRQ` or reset): Sub is paused at current PC.
                self.c.lines.ipl.advance(t, &IPL, cd(next_event - 4));
                *self.next_sub = next_event;
                continue;
            }
            if self.c.can_skip() && reset_settled && self.c.gate.drive_irq == 0 {
                // Dormant in `STOP` with no pending IRQ.
                self.c.skip(t, next_event - 4);
                *self.next_sub = next_event;
                continue;
            }

            // If IPL filter is mid-transition, reset just asserted, or Sub is bus-held with an
            // Effected cycle to retire, step a single Sub clock so the 2-clock filter and pins settle.
            if !ipl_settled || !reset_settled || wants_bus || self.c.lines.stopped {
                self.c.lines.ipl.advance(t, &IPL, cd(cur));
                let inputs = Inputs {
                    reset: self.c.lines.reset,
                    ipl: self.c.lines.ipl.sample(t, &IPL, cur),
                };
                let held = wants_bus && self.c.gate.granted;
                let step_end = cur.saturating_add(4);
                let (stop, err) = {
                    let (cpu, periph) = self.split_sub::<PAC, _>(md, exec.exec.observer());
                    let mut port = SubPlayBus::<PAC, false, _, _> {
                        hooks,
                        retired: 0,
                        changes: 0,
                        periph,
                        t: *t,
                        floor: cur,
                        bound: step_end,
                        held,
                        error: None,
                    };
                    let _sub = hooks.scope(Stage::Sub68000);
                    let stop = cpu.run(
                        &mut port,
                        &inputs,
                        Limit {
                            until: step_end,
                            steps: u32::MAX,
                        },
                    );
                    (stop, port.error)
                };
                if let Some((at, fault)) = err {
                    return Err((at, fault));
                }
                if stop == Stop::Dormant {
                    self.c.cpu.skip_to(cur);
                }
                self.c.lines.stopped = (self.c.lines.stopped && wants_bus)
                    || (stop == Stop::Dormant && !self.c.cpu.held_in_reset());
                *self.next_sub = step_end;
                continue;
            }

            // Fast path: Sub is Running, not bus-held, reset and IPL are settled!
            // Run `M68000::run` across the entire `[cur, next_event)` window in one call.
            self.c.lines.ipl.advance(t, &IPL, cd(cur));
            let inputs = Inputs {
                reset: self.c.lines.reset,
                ipl: self.c.lines.ipl.sample(t, &IPL, cur),
            };
            let (stop, final_bound, err) = {
                let (cpu, periph) = self.split_sub::<PAC, _>(md, exec.exec.observer());
                let mut port = SubPlayBus::<PAC, false, _, _> {
                    hooks,
                    retired: 0,
                    changes: 0,
                    periph,
                    t: *t,
                    floor: cur,
                    bound: next_event,
                    held: false,
                    error: None,
                };
                let _sub = hooks.scope(Stage::Sub68000);
                // A Main write at the end of the run reaches the cycle that
                // ends there, so the last iteration is a real one.
                let stop = cpu.run_polling(
                    &mut port,
                    &inputs,
                    Limit {
                        until: next_event,
                        steps: u32::MAX,
                    },
                    1,
                    SubPlayBus::repeat_stamp,
                );
                (stop, port.bound, port.error)
            };
            if let Some((at, fault)) = err {
                return Err((at, fault));
            }

            match stop {
                Stop::Bound => {
                    let reached = final_bound.max(cur.saturating_add(4)).min(next_event);
                    self.c.lines.ipl.advance(t, &IPL, cd(reached - 4));
                    self.c.drive_ipl(t, cd(reached));
                    *self.next_sub = reached;
                }
                Stop::Dormant => {
                    let at = self.c.cpu.now().max(cur);
                    self.c.cpu.skip_to(at);
                    self.c.lines.stopped = !self.c.cpu.held_in_reset();
                    let reached = at.saturating_add(4).min(next_event);
                    self.c.lines.ipl.advance(t, &IPL, cd(reached - 4));
                    *self.next_sub = reached;
                }
                Stop::Blocked => {
                    // Either stalled on 2M Word RAM (`end: None`), or a straddling/special
                    // cycle was placed into `self.c.cycle` with `effect = Some(eff)`.
                    let reached = if let Some(eff) = self.c.cycle.pending_effect() {
                        eff.min(next_event).max(cur.saturating_add(4))
                    } else {
                        next_event
                    };
                    self.c.lines.ipl.advance(t, &IPL, cd(reached - 4));
                    *self.next_sub = reached;
                }
            }
        }

        // End-of-slice catch-up for all CD devices to `(target_cd, target_cut)`.
        let (_, mut periph) = self.split_sub::<PAC, _>(md, exec.exec.observer());
        periph.catch_up_devices_play(hooks, t, target_cd, target_cd, osc_limit, target_cut)?;
        Ok(())
    }

    /// Earliest CD clock edge strictly inside `(cur, target_cd]` where a timer,
    /// drive IRQ, or CDC DTEI IRQ needs to interrupt Sub.
    fn next_sub_event_cd<const PAC: bool>(
        &self,
        t: &DomainTimebase,
        cur: u64,
        target_cd: u64,
    ) -> u64 {
        let mut bound = target_cd;
        if let Some(timer) = self.c.gate.deadline()
            && timer > cur
        {
            bound = bound.min(timer);
        }
        if let Some(drive_irq_cd) = self.next_drive_irq_cd::<PAC>(t)
            && drive_irq_cd > cur
        {
            bound = bound.min(drive_irq_cd);
        }
        if let Some(stamp) = stamp_stop(&self.c.gate, &self.c.cdc, self.config.word)
            && stamp > cur
        {
            bound = bound.min(stamp);
        }
        if self.c.gate.enables_cdc_irq()
            && let Some(dtei) = self.c.cdc.dtei_irq_edge()
            && dtei > cur
        {
            bound = bound.min(dtei);
        }
        bound
    }

    /// Next CD clock edge at which `drive_before` can raise a Sub IRQ (CDD 75 Hz
    /// tick / subcode publication, or CDC monitor / block-end status).
    fn next_drive_irq_cd<const PAC: bool>(&self, t: &DomainTimebase) -> Option<u64> {
        if PAC {
            return pac_irq_deadline(
                self.c.pac.as_ref().unwrap(),
                &self.c.cdd,
                &self.c.cdc,
                &self.c.stream,
            )
            .map(|edge| t.align_after(&CLOCK, Time::drive(edge)));
        }
        let drive_edge = self.c.cdd.deadline();
        let decoder_edge = if !self.c.stream.audio
            && self.c.cdc.decoding()
            && let Some(next) = self.c.stream.next
        {
            let target_idx = if self.c.cdc.writing() {
                2351
            } else {
                cdc::MONITOR_REPORT_BYTE
            };
            let idx = usize::from(self.c.stream.index);
            (idx <= target_idx).then(|| {
                next.saturating_add(
                    u64::try_from(target_idx - idx).unwrap() * (DriveClock::SAMPLE_EDGES / 4),
                )
            })
        } else {
            None
        };
        drive_edge
            .into_iter()
            .chain(decoder_edge)
            .min()
            .map(|edge| t.align_up(&CLOCK, Time::drive(edge)))
    }

    fn catch_up_for_sub_cycle_effect<const PAC: bool, O: Observer>(
        &mut self,
        md: &mut MdMachine,
        t: &DomainTimebase,
        edge: u64,
        observer: Option<&mut O>,
    ) -> Result<(), (Time, crate::RunFault)> {
        let req = *self.c.cycle.req();
        if matches!(req.kind, CycleKind::Iack | CycleKind::Pin) {
            return Ok(());
        }
        let (_, mut periph) = self.split_sub::<PAC, _>(md, observer);
        let address = crate::mld::sub_address::<PAC>(req.addr);
        match address {
            address if PAC && crate::mld::WINDOW.contains(&address) => {
                // The PAC transport will need to catch up before a deferred
                // register access can sample or change it.
                periph.drive_before_play(t, cd(edge))?;
            }
            0..=0x7ffff => {
                if periph.cdc.destination() == 5 {
                    periph.advance_cdc_play(t, edge)?;
                }
            }
            0x80000..=0xdffff => {
                let need_stamp = periph.gate.graphics.active();
                let need_cdc = periph.cdc.destination() == 7
                    && (periph.cdc.next.is_some() || periph.cdc.grant.is_some());
                if need_stamp && need_cdc {
                    periph.advance_cdc_and_stamp_play((), t, edge, StampLimit::before(edge))?;
                } else if need_stamp {
                    periph.advance_stamp_play(t, StampLimit::before(edge))?;
                } else if need_cdc {
                    periph.advance_cdc_play(t, edge)?;
                }
            }
            0xf0000..=0xf7fff => {
                periph.advance_pcm_and_cdc_wave_play(t, edge.saturating_add(1), edge)?;
            }
            0xf8000..=0xf81ff => {
                let off = address & 0x1fe;
                if off == 0 && req.kind.is_write() && req.strobes().1 && req.data & 1 == 0 {
                    periph.catch_up_devices_play(
                        (),
                        t,
                        edge.saturating_add(1),
                        edge,
                        edge,
                        cd(edge),
                    )?;
                } else if matches!(off, 2 | 4..=10 | 0x34..=0x4a | 0x58..=0x68 | 0x100..=0x1fe) {
                    if matches!(off, 2 | 4..=10) {
                        if periph.cdc.destination() == 4
                            && (periph.cdc.next.is_some() || periph.cdc.grant.is_some())
                        {
                            periph.advance_pcm_and_cdc_wave_play(t, edge, edge)?;
                            if off == 2 && periph.gate.graphics.active() {
                                periph.advance_stamp_play(t, StampLimit::before(edge))?;
                            }
                        } else if off == 2 && periph.gate.graphics.active() {
                            periph.advance_cdc_and_stamp_play(
                                (),
                                t,
                                edge,
                                StampLimit::before(edge),
                            )?;
                        } else {
                            periph.advance_cdc_play(t, edge)?;
                        }
                    } else if matches!(off, 0x58..=0x66) && periph.gate.graphics.active() {
                        periph.advance_stamp_play(t, StampLimit::before(edge))?;
                    }
                    if matches!(off, 4..=10 | 0x34..=0x4a | 0x68 | 0x100..=0x1fe) {
                        periph.drive_before_play(t, cd(edge))?;
                    }
                }
            }
            _ => {}
        }
        periph.yield_cdc_beat(edge, address);
        Ok(())
    }
}

/// Whether a CDC DMA is in progress.
const fn dma_runs(cdc: &cdc::Cdc) -> bool {
    cdc.next.is_some() || cdc.grant.is_some()
}

/// Edge at which the stamp job has to stop Sub.
///
/// Only the last step of a job reaches Sub by itself: it raises level 1. Each
/// Word RAM cycle and each write of a register that the job depends on brings
/// the job up to date first, so Sub can run through the other steps. A bound
/// that comes before the real end (Word RAM refresh delays a job) only costs
/// one more turn. While a CDC DMA runs, both share Word RAM and the end of
/// every beat is a stop.
fn stamp_stop(gate: &Gate, cdc: &cdc::Cdc, word: WordRamProfile) -> Option<u64> {
    let owned = gate.word.main_blocked();
    let edge = if dma_runs(cdc) {
        gate.graphics.next_effect(owned, word)
    } else {
        gate.graphics.earliest_finish(owned, word)
    };
    edge.map(|edge| edge.next_multiple_of(4))
}

/// Whether a Sub cycle at `address` can hold Word RAM against the stamp job.
const fn stamp_shares(address: u32) -> bool {
    matches!(address, 0x80000..=0xbffff)
}

/// Whether a Sub cycle at `address` uses the memory of CDC `destination`.
const fn dma_shares(destination: u8, address: u32) -> bool {
    match destination {
        4 => matches!(address, 0xf0000..=0xf7fff) && (address >> 1) & 0x1fff >= 0x1000,
        5 => address < 0x80000,
        7 => matches!(address, 0x80000..=0xdffff),
        _ => false,
    }
}

/// Whether a Sub cycle reads a gate array register that holds still between two
/// stops of a run: the memory mode, the communication flags and the
/// communication words. Only Sub itself or a Main effect changes one, and a
/// Main effect ends the run of Sub. The read has no effect of its own.
const fn steady_register(req: &CycleReq, address: u32) -> bool {
    !req.kind.is_write() && matches!(address & !1, 0xf8002 | 0xf800e..=0xf802e)
}

fn sub_prg_read(req: &CycleReq) -> bool {
    req.addr & 0xf_ffff < 0x80000 && matches!(req.kind, CycleKind::Read | CycleKind::Fetch)
}

// Count strobes once at effect, whether the grant crossed a slice or
// completed inline. A Sub host read is separate from CDC destination DMA.
fn count_host_read<const PAC: bool>(hooks: impl Hooks, req: &CycleReq) {
    if !req.kind.is_write() && crate::mld::sub_address::<PAC>(req.addr) & !1 == 0xf8008 {
        hooks.work(Stage::CdDrive, 1);
    }
}

/// Fast Sub 68000 bus port for Play line slices. Completes eligible cycles
/// strictly before `bound` inline via `Access::Done`, and parks straddling or
/// stalled cycles in `periph.cycle` so state invariants hold at every cut.
struct SubPlayBus<'a, const PAC: bool, const LOOKAHEAD: bool, H, O> {
    hooks: H,
    retired: u64,
    /// Cycles that are not a steady read (see [`steady_register`]).
    changes: u64,
    periph: SubPeripherals<'a, PAC, O>,
    t: DomainTimebase,
    floor: u64,
    bound: u64,
    held: bool,
    error: Option<(Time, crate::RunFault)>,
}

impl<const PAC: bool, const LOOKAHEAD: bool, H: Hooks, O: Observer>
    SubPlayBus<'_, PAC, LOOKAHEAD, H, O>
{
    /// Equal at two edges when every cycle between them was a steady read.
    fn repeat_stamp(&self, edge: u64) -> Option<u64> {
        (edge >= self.floor).then_some(self.changes)
    }

    fn grant_deferred(
        &mut self,
        req: &CycleReq,
        at: u64,
        clocks: u32,
        end: Option<u64>,
        keep_arbitration: bool,
    ) -> Access {
        if !keep_arbitration {
            self.periph.lines.arbitration = None;
        }
        let timing = Timing {
            grant: at,
            sample: SampleAt::None,
            effect: end,
            end,
        };
        *self.periph.cycle = Transaction::posted(*req);
        assert!(self.periph.cycle.grant(0, timing, clocks));
        Access::Granted(timing)
    }

    fn word_ram_timing(&mut self, req: &CycleReq, at: u64, clocks: u32) -> (bool, u64) {
        let mode = self.periph.gate.word;
        let wait = mode.sub_wait(crate::mld::sub_address::<PAC>(req.addr));
        self.periph.lines.word_mode = mode;
        if wait {
            self.periph.lines.arbitration = None;
            return (true, at);
        }
        let stamp_end = self.periph.gate.graphics.occupied_until();
        let select = self
            .periph
            .config
            .word
            .select(stamp_end.unwrap_or(0).max(at));
        self.periph.lines.arbitration = (select > at).then_some(select);
        let base_end = at.saturating_add(4 * u64::from(clocks));
        let stamp_wait = stamp_end.is_some_and(|release| release > at);
        let end = if stamp_wait {
            base_end.max(select.saturating_add(1).next_multiple_of(4))
        } else {
            base_end.saturating_add((select - at).next_multiple_of(4))
        };
        (false, end)
    }
}

impl<const PAC: bool, const LOOKAHEAD: bool, H: Hooks, O: Observer>
    SubPlayBus<'_, PAC, LOOKAHEAD, H, O>
{
    // Keep peripheral arbitration out of the instruction-fetch path.
    #[inline(never)]
    #[allow(clippy::too_many_lines)] // Exhaustive non-PRG address-space dispatch.
    fn mapped_cycle(
        &mut self,
        req: &CycleReq,
        address: u32,
        at: u64,
        clocks: u32,
        base_end: u64,
    ) -> Access {
        // Hot path 2: Word RAM ($80000..$DFFFF)
        if address < 0xe0000 {
            let mut woke_irq = false;
            let need_stamp = self.periph.gate.graphics.active();
            let need_cdc = self.periph.cdc.destination() == 7
                && (self.periph.cdc.next.is_some() || self.periph.cdc.grant.is_some());
            if need_stamp || need_cdc {
                let request = StampLimit::sub_request(at, self.periph.md.reverse_rank());
                let res = if need_stamp && need_cdc {
                    self.periph
                        .advance_cdc_and_stamp_play((), &self.t, at, request)
                } else if need_stamp {
                    self.periph.advance_stamp_play(&self.t, request)
                } else {
                    self.periph.advance_cdc_play(&self.t, at)
                };
                match res {
                    Ok(Some(_)) => woke_irq = true,
                    Ok(None) => {}
                    Err(err) => {
                        self.error = Some(err);
                        return Access::Posted;
                    }
                }
            }
            let (wait, end) = self.word_ram_timing(req, at, clocks);
            if wait {
                #[cfg(test)]
                crate::x32cd::differential::record("blocked", at, req.addr, req.data);
                return self.grant_deferred(req, at, clocks, None, true);
            }
            if end >= self.bound {
                return self.grant_deferred(req, at, clocks, Some(end), true);
            }
            if need_stamp || need_cdc {
                let access = StampLimit {
                    hold: stamp_shares(address).then_some(end),
                    ..StampLimit::before(end)
                };
                let res = if need_stamp && need_cdc {
                    self.periph
                        .advance_cdc_and_stamp_play((), &self.t, end, access)
                } else if need_stamp {
                    self.periph.advance_stamp_play(&self.t, access)
                } else {
                    self.periph.advance_cdc_play(&self.t, end)
                };
                match res {
                    Ok(irq) => woke_irq |= irq.is_some(),
                    Err(err) => {
                        self.error = Some(err);
                        return Access::Posted;
                    }
                }
                self.periph.yield_cdc_beat(end, address);
            }
            let word = match self
                .periph
                .gate
                .word
                .access(Port::Sub, req, self.periph.word)
            {
                Ok(w) => w,
                Err(why) => {
                    self.error = Some((cd(end), why.into()));
                    return Access::Posted;
                }
            };
            #[cfg(test)]
            crate::x32cd::differential::bus("sub", end, req, word.into());
            if woke_irq || self.periph.gate.drive_irq != 0 {
                self.bound = end;
            }
            let data = if req.size == Size::Byte {
                u32::from(word.to_be_bytes()[(req.addr & 1) as usize])
            } else {
                u32::from(word)
            };
            return Access::Done(Cycle {
                grant: at,
                sample: SampleAt::None,
                effect: end,
                end,
                data,
                status: CycleStatus::Ok,
            });
        }

        // Any remaining area uses base_end; defer straddling cycles.
        if base_end >= self.bound {
            return self.grant_deferred(req, at, clocks, Some(base_end), false);
        }

        let word = match address {
            address if PAC && crate::mld::WINDOW.contains(&address) => {
                // Leave incoming bus data sourced from the Sub's IRC at
                // the effect edge, as with PCM's un-driven upper lane.
                if !req.kind.is_write() && !req.strobes().1 {
                    self.bound = base_end;
                    return self.grant_deferred(req, at, clocks, Some(base_end), false);
                }
                // Match the deferred path so the PAC transport can sample
                // and apply changes at the same effect edge.
                if let Err(err) = self.periph.drive_before_play(&self.t, cd(base_end)) {
                    self.error = Some(err);
                    return Access::Posted;
                }
                let first = self.periph.config.drive.align_up(self.t, cd(base_end));
                let value = self.periph.access_pac(req, first, cd(base_end));
                if req.kind.is_write() && req.strobes().1 || self.periph.gate.drive_irq != 0 {
                    self.bound = base_end;
                }
                value
            }
            0xe0000..=0xeffff => {
                match super::bram::access(self.periph.bram, self.periph.bram_generation, req, false)
                {
                    Ok(w) => w,
                    Err(why) => {
                        self.error = Some((cd(base_end), why.into()));
                        return Access::Posted;
                    }
                }
            }
            0xf0000..=0xf7fff => {
                // Even-byte PCM reads depend on CPU IRC; defer to outer `effect()` which can read IRC.
                if !req.kind.is_write() && !req.strobes().1 {
                    self.bound = base_end;
                    return self.grant_deferred(req, at, clocks, Some(base_end), false);
                }
                match self.periph.advance_pcm_and_cdc_wave_play(
                    &self.t,
                    base_end.saturating_add(1),
                    base_end,
                ) {
                    Ok(Some(_)) => self.bound = base_end,
                    Ok(None) => {
                        if self.periph.gate.drive_irq != 0 {
                            self.bound = base_end;
                        }
                    }
                    Err(err) => {
                        self.error = Some(err);
                        return Access::Posted;
                    }
                }
                self.periph.yield_cdc_beat(base_end, address);
                let Ok(word) = self
                    .periph
                    .pcm
                    .access(req, base_end, false, 0, self.periph.wave)
                else {
                    self.error = Some((cd(base_end), Unknown::PcmWave.into()));
                    return Access::Posted;
                };
                word
            }
            0xf8004..=0xf800b => {
                let level_before = self.periph.gate.level();
                let cdc_res = if self.periph.cdc.destination() == 4
                    && (self.periph.cdc.next.is_some() || self.periph.cdc.grant.is_some())
                {
                    self.periph
                        .advance_pcm_and_cdc_wave_play(&self.t, base_end, base_end)
                } else {
                    self.periph.advance_cdc_play(&self.t, base_end)
                };
                if let Err(err) = cdc_res {
                    self.error = Some(err);
                    return Access::Posted;
                }
                if let Err(err) = self.periph.drive_before_play(&self.t, cd(base_end)) {
                    self.error = Some(err);
                    return Access::Posted;
                }
                let was = self.periph.cdc.irq();
                let res =
                    match self
                        .periph
                        .cdc
                        .register(Port::Sub, address & 0x1fe, req, base_end, false)
                    {
                        Ok(w) => w,
                        Err(why) => {
                            self.error = Some((cd(base_end), why.into()));
                            return Access::Posted;
                        }
                    };
                count_host_read::<PAC>(self.hooks, req);
                if !was && self.periph.cdc.irq() {
                    self.periph.gate.latch_cdc_irq();
                }
                // A DMA that starts here shares Word RAM with the stamp job
                // step by step. Bring the job up to this edge first.
                if self.periph.gate.graphics.active() && dma_runs(self.periph.cdc) {
                    if let Err(err) = self
                        .periph
                        .advance_stamp_play(&self.t, StampLimit::before(base_end))
                    {
                        self.error = Some(err);
                        return Access::Posted;
                    }
                    if let Some(stamp) = self.periph.stamp_stop() {
                        self.bound = self.bound.min(stamp.max(base_end));
                    }
                }
                if self.periph.gate.level() != level_before || self.periph.gate.drive_irq != 0 {
                    self.bound = base_end;
                } else if self.periph.gate.enables_cdc_irq()
                    && let Some(dtei) = self.periph.cdc.dtei_irq_edge()
                    && dtei < self.bound
                {
                    self.bound = dtei.max(base_end);
                }
                res
            }
            0xf8068..=0xf8069 | 0xf8100..=0xf81ff if !req.kind.is_write() => {
                if let Err(err) = self.periph.drive_before_play(&self.t, cd(base_end)) {
                    self.error = Some(err);
                    return Access::Posted;
                }
                if self.periph.gate.drive_irq != 0 {
                    self.bound = base_end;
                }
                match self.periph.gate.read_subcode(address & 0x1fe, false) {
                    Ok(w) => w,
                    Err(why) => {
                        self.error = Some((cd(base_end), why.into()));
                        return Access::Posted;
                    }
                }
            }
            0xf8034..=0xf804b => {
                if let Err(err) = self.periph.drive_before_play(&self.t, cd(base_end)) {
                    self.error = Some(err);
                    return Access::Posted;
                }
                let first = self
                    .periph
                    .config
                    .drive
                    .align_up(DomainTimebase::new(self.periph.config.epoch), cd(base_end));
                let res = match self.periph.cdd.register(address & 0x1fe, req, first, false) {
                    Ok(w) => w,
                    Err(why) => {
                        self.error = Some((cd(base_end), why.into()));
                        return Access::Posted;
                    }
                };
                if address & 0x1fe == 0x34 && req.kind.is_write() {
                    self.periph.cdd.note_fader(self.periph.diagnostics);
                    self.periph.stream.fade =
                        if self.periph.stream.gain == self.periph.cdd.gain_target {
                            None
                        } else {
                            first.checked_next_multiple_of(DriveClock::SAMPLE_EDGES)
                        };
                }
                if self.periph.gate.drive_irq != 0
                    || PAC && req.kind.is_write() && matches!(address & 0x1fe, 0x36 | 0x4a)
                {
                    self.bound = base_end;
                }
                res
            }
            0xf8058..=0xf8067 => {
                if self.periph.gate.graphics.active() {
                    match self
                        .periph
                        .advance_stamp_play(&self.t, StampLimit::before(base_end))
                    {
                        Ok(Some(_)) => {
                            self.bound = base_end;
                        }
                        Ok(None) => {}
                        Err(err) => {
                            self.error = Some(err);
                            return Access::Posted;
                        }
                    }
                }
                let res = match self.periph.gate.graphics.register(
                    address & 0x1fe,
                    req,
                    base_end,
                    self.periph.gate.word.can_start_stamp(false),
                    false,
                ) {
                    Ok(w) => w,
                    Err(why) => {
                        self.error = Some((cd(base_end), why.into()));
                        return Access::Posted;
                    }
                };
                if let Some(stamp) = self.periph.stamp_stop()
                    && stamp < self.bound
                {
                    self.bound = stamp.max(base_end);
                }
                res
            }
            0xf8000..=0xf81ff => {
                let off = address & 0x1fe;
                if off == 0 && req.kind.is_write() && req.strobes().1 && req.data & 1 == 0 {
                    // RES0 peripheral reset: catch up all peripherals before resetting them.
                    if let Err(err) = self.periph.catch_up_devices_play(
                        (),
                        &self.t,
                        base_end.saturating_add(1),
                        base_end,
                        base_end,
                        cd(base_end),
                    ) {
                        self.error = Some(err);
                        return Access::Posted;
                    }
                    let pcm_before = self.periph.pcm.held;
                    let cdda_before = self.periph.stream.held;
                    self.periph.pcm.reset(self.periph.wave);
                    self.periph.cdc.peripheral_reset();
                    if PAC {
                        let at = self.periph.config.drive.align_up(self.t, cd(base_end));
                        self.periph.reset_pac_drive(at);
                    } else {
                        self.periph
                            .cdd
                            .reset(self.periph.config.media(self.periph.inserted));
                    }
                    *self.periph.stream = Stream::power();
                    if self.periph.pcm.held != pcm_before {
                        self.periph.md.change_pcm_deferred(
                            base_end,
                            self.periph.config.epoch,
                            self.periph.pcm.held,
                        );
                    }
                    if self.periph.stream.held != cdda_before {
                        self.periph.md.change_cdda_deferred(
                            base_end,
                            self.periph.config.epoch,
                            self.periph.stream.held,
                        );
                    }
                    self.bound = base_end;
                } else if off == 2 && req.kind.is_write() {
                    // Word RAM MODE/RET write: catch up Stamp & CDC before changing mappings.
                    let catch_res = if self.periph.cdc.destination() == 4
                        && (self.periph.cdc.next.is_some() || self.periph.cdc.grant.is_some())
                    {
                        let a = self
                            .periph
                            .advance_pcm_and_cdc_wave_play(&self.t, base_end, base_end);
                        match a {
                            Ok(irq) if self.periph.gate.graphics.active() => self
                                .periph
                                .advance_stamp_play(&self.t, StampLimit::before(base_end))
                                .map(|s| irq.into_iter().chain(s).max()),
                            other => other,
                        }
                    } else if self.periph.gate.graphics.active() {
                        self.periph.advance_cdc_and_stamp_play(
                            (),
                            &self.t,
                            base_end,
                            StampLimit::before(base_end),
                        )
                    } else {
                        self.periph.advance_cdc_play(&self.t, base_end)
                    };
                    match catch_res {
                        Ok(Some(_)) => self.bound = base_end,
                        Ok(None) => {}
                        Err(err) => {
                            self.error = Some(err);
                            return Access::Posted;
                        }
                    }
                }
                let owned_before = self.periph.gate.word.main_blocked();
                let level_before = self.periph.gate.level();
                let res = match gate::register_sub::<PAC>(
                    self.periph.gate,
                    off,
                    req,
                    base_end,
                    self.periph.pac,
                ) {
                    Ok(w) => w,
                    Err(why) => {
                        self.error = Some((cd(base_end), why.into()));
                        return Access::Posted;
                    }
                };
                if off == 2 && req.kind.is_write() && self.periph.diagnostics.enabled() {
                    gate::note_word_ram(self.periph.gate, self.periph.diagnostics);
                }
                if !owned_before && self.periph.gate.word.main_blocked() {
                    self.periph.gate.graphics.release(base_end);
                    if let Some(stamp) = self.periph.stamp_stop()
                        && stamp < self.bound
                    {
                        self.bound = stamp.max(base_end);
                    }
                }
                if off == 0x30
                    && req.kind.is_write()
                    && let Some(expiry) = self.periph.gate.deadline()
                    && expiry < self.bound
                {
                    self.bound = expiry.max(base_end);
                }
                if self.periph.gate.level() != level_before || self.periph.gate.drive_irq != 0 {
                    self.bound = base_end;
                }
                res
            }
            0xf8200..=0xfffff => {
                self.error = Some((cd(base_end), Unknown::Reserved.into()));
                return Access::Posted;
            }
            _ => {
                self.error = Some((cd(base_end), Unknown::BusEffect.into()));
                return Access::Posted;
            }
        };

        let data = if req.size == Size::Byte {
            u32::from(word.to_be_bytes()[(req.addr & 1) as usize])
        } else {
            u32::from(word)
        };
        #[cfg(test)]
        crate::x32cd::differential::bus("sub", base_end, req, data);
        Access::Done(Cycle {
            grant: at,
            sample: SampleAt::None,
            effect: base_end,
            end: base_end,
            data,
            status: CycleStatus::Ok,
        })
    }
}

impl<const PAC: bool, const LOOKAHEAD: bool, H: Hooks, O: Observer> Bus
    for SubPlayBus<'_, PAC, LOOKAHEAD, H, O>
{
    const OBSERVED: bool = false;
    const COUNT_STEPS: bool = false;

    fn instruction_retired(&mut self, _: u64) {
        // The private-read proof can be discarded. Only publish its count
        // if finish_sub_read_ahead actually adopts the resulting CPU image.
        if LOOKAHEAD {
            if H::SPLIT_SH {
                self.retired += 1;
            }
        } else if H::SPLIT_SH {
            self.hooks.work(Stage::Sub68000, 1);
        }
    }

    #[inline]
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if LOOKAHEAD && !sub_prg_read(req) {
            self.bound = self.bound.min(req.request.edge.max(self.floor));
            return Access::Posted;
        }
        let phase = self.periph.cycle.phase();
        if phase == RecordPhase::Granted {
            debug_assert_eq!(self.periph.cycle.req(), req);
            return Access::Granted(self.periph.cycle.timing());
        }
        if phase == RecordPhase::Posted {
            debug_assert_eq!(self.periph.cycle.req(), req);
            if self.held {
                return Access::Posted;
            }
            *self.periph.cycle = Transaction::default();
        } else if self.held {
            *self.periph.cycle = Transaction::posted(*req);
            return Access::Posted;
        }

        let at = req.request.edge.max(self.floor);
        let clocks = 4 + u32::from(req.extra_clocks);
        let base_end = at.saturating_add(4 * u64::from(clocks));

        match req.kind {
            CycleKind::Pin => {
                self.changes += 1;
                if base_end >= self.bound {
                    return self.grant_deferred(req, at, clocks, Some(base_end), false);
                }
                self.error = Some((cd(base_end), Unknown::ResetFanout.into()));
                return Access::Posted;
            }
            CycleKind::Iack => {
                self.changes += 1;
                if base_end >= self.bound {
                    return self.grant_deferred(req, at, clocks, Some(base_end), false);
                }
                let level = u8::try_from((req.addr >> 1) & 7).unwrap();
                self.periph.diagnostics.sub_iack(level);
                let vector = self.periph.gate.iack(level);
                self.bound = base_end;
                return Access::Done(Cycle {
                    grant: at,
                    sample: SampleAt::None,
                    effect: base_end,
                    end: base_end,
                    data: vector,
                    status: CycleStatus::Ok,
                });
            }
            _ => {}
        }

        let address = crate::mld::sub_address::<PAC>(req.addr);

        // Hot path 1: PRG RAM ($00000..$7FFFF)
        if address < 0x80000 {
            if base_end >= self.bound {
                return self.grant_deferred(req, at, clocks, Some(base_end), false);
            }
            self.changes += u64::from(req.kind.is_write());
            if self.periph.cdc.destination() == 5
                && (self.periph.cdc.next.is_some() || self.periph.cdc.grant.is_some())
            {
                self.changes += 1;
                match self.periph.advance_cdc_play(&self.t, base_end) {
                    Ok(Some(_)) => self.bound = base_end,
                    Ok(None) => {
                        if self.periph.gate.drive_irq != 0 {
                            self.bound = base_end;
                        }
                    }
                    Err(err) => {
                        self.error = Some(err);
                        return Access::Posted;
                    }
                }
                self.periph.yield_cdc_beat(base_end, address);
            }
            let data = self.periph.access_prg(req);
            return Access::Done(Cycle {
                grant: at,
                sample: SampleAt::None,
                effect: base_end,
                end: base_end,
                data,
                status: CycleStatus::Ok,
            });
        }

        self.changes += u64::from(!steady_register(req, address));
        self.mapped_cycle(req, address, at, clocks, base_end)
    }

    #[inline]
    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        debug_assert!(self.periph.cycle.granted(master, seq));
        self.periph
            .cycle
            .retire()
            .map_or(Finish::Pending, Finish::Done)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.periph.lines.decided = self.periph.lines.reset.edge_id;
        self.periph.lines.awaiting_release = true;
        self.periph.cycle.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {
        self.periph.lines.decided = self.periph.lines.reset.edge_id;
    }

    fn exit_reset(&mut self, master: u8, at: u64) {
        debug_assert_eq!(master, sub::SUB);
        debug_assert!(at < self.until());
        self.periph.lines.awaiting_release = false;
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.periph.cycle.granted(master, seq)
    }

    #[inline]
    fn until(&self) -> u64 {
        self.bound
    }

    #[inline]
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }

    #[inline]
    fn fold_start(&self) -> bool {
        true
    }
}
