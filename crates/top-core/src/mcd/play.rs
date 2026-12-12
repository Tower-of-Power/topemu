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

use core::cmp::Ordering;
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, RecordPhase,
    SampleAt, Size, Stop, Timing, Transaction,
};
use top_m68000::Inputs;
use top_state::MemBlock;
use top_time::{DomainTimebase, DriveClock, Time, Timebase};

use super::{
    Boot, CLOCK, CdBios, CdConfig, CdMachine, Crossing, Frame, FrameSource, MD, MdCd, MediaFault,
    Stream, Unknown, Window, cdc, cdd,
    gate::{Gate, Port},
    graphics, pcm,
    sub::{self, IPL, Island, Lines, cd},
};
use crate::{
    Composition, Exec, Execution, MdMachine,
    profile::{Hooks, Stage},
};

/// One Mega Drive scanline in MD reference ticks (`3420 * 3`, both NTSC and PAL, H32 and H40).
const LINE_TICKS: u64 = 3420 * 3;

/// Borrowed view of CD-side state passed into `DevicesCdPlay` during a Main Play slice.
pub(crate) struct CdPlayView<'a> {
    c: &'a mut Island,
    dma_latch: &'a mut u16,
    crossings: &'a mut [Crossing; 3],
    config: &'a CdConfig,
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
    /// directly inside `DevicesCdPlay` without forcing an early Sub sync.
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
                // Word RAM status, COMM flags, and command/status mailbox reads:
                // resolved at slice granularity without forcing a per-poll Sub sync.
                2 | 0x0e | 0x10..=0x2e => !req.kind.is_write(),
                // CDC mode/host reads (4, 8), stopwatch (0x0c), writes, and reserved:
                // force early sync or error handling on the outer path.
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
        at: u64,
        base: (Timing, u32),
    ) -> Option<Timing> {
        if !self.can_inline_crossing(&req, address) {
            return None;
        }
        let (mut timing, charged) = base;
        let time = DomainTimebase::with_drive(self.config.epoch, self.config.drive);
        let (select, dtack) = Crossing::for_address(
            &time,
            req.master,
            at,
            address,
            self.config.word,
            self.config.boot,
        );
        if let Some(effect) = timing.effect
            && dtack > effect
        {
            let stretch = dtack - effect;
            timing.effect = Some(dtack);
            timing.end = timing.end.map(|end| end.saturating_add(stretch));
            if let SampleAt::At(edge) = timing.sample {
                timing.sample = SampleAt::At(edge.saturating_add(stretch));
            }
        }
        let mut cycle = Transaction::posted(req);
        assert!(cycle.grant(0, timing, charged));
        self.crossings[usize::from(req.master)] = Crossing {
            cycle,
            address,
            select,
            dtack,
            word: self.c.gate.word,
        };
        Some(timing)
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
        self.crossings[master] = Crossing::idle();
        value
    }
}

/// Split-borrow view of all CD peripherals excluding `Island::cpu`, allowing
/// `SubPlayBus` to catch up CD devices directly inside `M68000::run`.
struct SubPeripherals<'a> {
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

impl SubPeripherals<'_> {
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

    fn advance_stamp_play(
        &mut self,
        t: &DomainTimebase,
        limit_osc: u64,
    ) -> Result<Option<u64>, (Time, crate::RunFault)> {
        let mut finished = None;
        while let Some(edge) = self.stamp_deadline() {
            if edge >= limit_osc {
                break;
            }
            if self.gate.graphics.occupied_until() == Some(edge) {
                let result = self
                    .gate
                    .graphics
                    .effect(self.word, self.gate.word.stamp_priority(), false)
                    .map_err(|why| (cd(edge), why.into()))?;
                if result.finished {
                    self.gate.stamp_done();
                    self.drive_ipl(t, cd(edge));
                    finished = Some(edge);
                }
            } else {
                self.gate
                    .graphics
                    .grant(edge, None, false)
                    .map_err(|why| (cd(edge), why.into()))?;
            }
        }
        Ok(finished)
    }

    /// Advance CDC DMA and Graphics Stamp up to `(limit_cd, limit_osc)`.
    /// Interleaves them in edge order only when both target Word RAM concurrently.
    fn advance_cdc_and_stamp_play(
        &mut self,
        hooks: impl Hooks,
        t: &DomainTimebase,
        limit_cd: u64,
        limit_osc: u64,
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
            let stamp_irq = self.advance_stamp_play(t, limit_osc)?;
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
            let stamp_next = self.stamp_deadline().filter(|&e| e < limit_osc);
            let Some(edge) = cdc_next.into_iter().chain(stamp_next).min() else {
                break;
            };
            if stamp_next == Some(edge) && self.gate.graphics.occupied_until() == Some(edge) {
                if let Some(f) = self.advance_stamp_play(t, edge.saturating_add(1))? {
                    irq_edge = Some(f);
                }
            }
            if cdc_next == Some(edge) {
                // Step only this edge; if stamp is also due at `edge`, deny CDC beat.
                if self.cdc.grant == Some(edge) {
                    let denied = stamp_next == Some(edge)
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
            if stamp_next == Some(edge) && self.gate.graphics.occupied_until().is_none() {
                if let Some(f) = self.advance_stamp_play(t, edge.saturating_add(1))? {
                    irq_edge = Some(f);
                }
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
            self.advance_stamp_play(t, osc_limit)?;
        } else {
            self.advance_cdc_and_stamp_play(hooks, t, cdc_limit, osc_limit)?;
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
                .tick(self.config.media(self.inserted))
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
    fn split_sub(&mut self) -> (&mut top_m68000::M68000, SubPeripherals<'_>) {
        let CdMachine {
            md,
            c,
            config,
            frame_cache,
            ..
        } = self;
        let Island {
            cpu,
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
        } = c;
        (
            cpu,
            SubPeripherals {
                md,
                config,
                frame_cache,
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

    /// Entry point for unobserved, non-strict Play mode using line-slice scheduling.
    pub(super) fn advance_play<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        mut md_at: u64,
        target: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        let hooks = exec.exec.hooks();
        let _scheduler = hooks.scope(Stage::Scheduler);
        self.publish_pending_cdda(exec);
        let t = DomainTimebase::with_drive(self.config.epoch, self.config.drive);
        let cd_limit = t.align_up(&CLOCK, target);
        let mut window = Window::default();

        loop {
            if md_at >= exec.target && self.next_sub >= cd_limit {
                break;
            }
            let (md_end, cd_end, slice_cut) =
                self.next_play_slice(&t, md_at, exec.target, cd_limit, target);

            // Phase 1: Main (MD island) runs first to `md_end` with deferred CD audio mixing.
            self.md.set_defer_cd_mix(true);
            let main_res = self.run_main_slice(exec, &t, &mut md_at, md_end, cd_limit, &mut window);
            self.md.set_defer_cd_mix(false);
            main_res?;
            if exec.device_stop.is_some() {
                self.md.flush_cd_audio(hooks);
                break;
            }

            // Phase 2: Sub 68000 and CD devices advance to the same cut.
            self.run_sub_and_devices_to(exec, &t, cd_end, slice_cut)?;

            // Phase 3: Mix and emit any 48 kHz samples buffered during this slice.
            self.md.flush_cd_audio(hooks);
        }

        if exec.device_stop.is_none() {
            // Reconcile any drive or stamp deadlines strictly before `target`.
            let (_, mut periph) = self.split_sub();
            {
                let _drive = hooks.scope(Stage::CdDrive);
                periph.drive_before_play(&t, target)?;
            }
            let osc_limit = t.align_up(&graphics::OSCILLATOR, target);
            {
                let _stamp = periph
                    .gate
                    .graphics
                    .active()
                    .then(|| hooks.scope(Stage::CdStamp));
                periph.advance_stamp_play(&t, osc_limit)?;
            }
            self.md.flush_cd_audio(hooks);
        }
        Ok(())
    }

    fn next_play_slice(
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
        let mut md_end = ((md_at / LINE_TICKS) + 1)
            .saturating_mul(LINE_TICKS)
            .min(exec_target);
        let (mut cd_end, mut slice_cut) = if md_end == exec_target {
            (cd_limit, target)
        } else {
            let cut = Time::md(md_end);
            (t.align_up(&CLOCK, cut).min(cd_limit), cut)
        };
        // A running Sub timer cuts the line short when it expires inside this slice.
        if let Some(timer_cd) = self.c.gate.deadline()
            && timer_cd > self.next_sub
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

    /// Run MD from `*md_at` to `slice_md`, handling forced early syncs whenever
    /// `DevicesCdPlay` posts a crossing that must synchronize with Sub/CD devices.
    #[allow(clippy::too_many_lines)] // Main-slice loop with forced early sync and crossing grant.
    fn run_main_slice<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        md_at: &mut u64,
        slice_md: u64,
        cd_limit: u64,
        window: &mut Window,
    ) -> Result<(), (Time, crate::RunFault)> {
        // Any crossing already pending at slice entry (e.g., carried across a cut)
        // is tracked in `sync_mask` so it resolves cleanly at its effect edge.
        let mut sync_mask = 0u8;
        for (i, cross) in self.crossings.iter().enumerate() {
            if cross.cycle.pending_effect().is_some() {
                sync_mask |= 1 << i;
            }
        }

        loop {
            if *md_at >= slice_md {
                return Ok(());
            }

            let next_sync = (0..3)
                .filter(|&i| sync_mask & (1 << i) != 0)
                .filter_map(|i| self.crossings[i].cycle.pending_effect())
                .min();

            if next_sync == Some(*md_at) {
                let at = *md_at;
                let md_time = Time::md(at);
                let has_write = (0..3).any(|i| {
                    sync_mask & (1 << i) != 0
                        && self.crossings[i].cycle.pending_effect() == Some(at)
                        && self.crossings[i].cycle.req().kind.is_write()
                });
                // A Sub receiver samples Main writes strictly after their drive edge.
                let sync_cd = if has_write {
                    t.align_after(&CLOCK, md_time)
                } else {
                    t.align_up(&CLOCK, md_time)
                }
                .min(cd_limit);
                // Forced early sync: catch Sub + CD devices up to Main's effect edge.
                self.run_sub_and_devices_to(exec, t, sync_cd, md_time)?;

                let owned_before = self.c.gate.word.main_blocked();
                let edge = t
                    .align_after(&graphics::OSCILLATOR, md_time)
                    .saturating_sub(1);
                for write in [false, true] {
                    for i in 0..3 {
                        if sync_mask & (1 << i) == 0 {
                            continue;
                        }
                        let cross = self.crossings[i];
                        let req = *cross.cycle.req();
                        if cross.cycle.pending_effect() != Some(at) || req.kind.is_write() != write
                        {
                            continue;
                        }
                        let value = self
                            .main_effect(cross, edge, false)
                            .map_err(|why| (md_time, why.into()))?;
                        window.effects[i] = Some((req, value));
                        self.crossings[i] = Crossing::idle();
                        sync_mask &= !(1 << i);
                    }
                }
                if !owned_before && self.c.gate.word.main_blocked() {
                    self.c
                        .gate
                        .graphics
                        .release(t.align_up(&graphics::OSCILLATOR, md_time));
                }
                self.wake_word(t, md_time)?;
                self.c.drive_ipl(t, md_time);
                continue;
            }

            let limit = next_sync.map_or(slice_md, |eff| eff.min(slice_md));
            let reached = {
                let mut view = CdPlayView {
                    c: &mut self.c,
                    dma_latch: &mut self.dma_latch,
                    crossings: &mut self.crossings,
                    config: &self.config,
                };
                let mut at = *md_at;
                exec.md_window(at, limit, |exec, from| {
                    at = self.md.run_cd_play(exec, from, window, &mut view);
                });
                at
            };
            *md_at = reached;
            if exec.device_stop.is_some() {
                return Ok(());
            }

            if let Some((req, address)) = window.post.take() {
                let (mut timing, charged) = self.md.cd_timing(&req, reached);
                let (mut select, mut dtack) = Crossing::for_address(
                    t,
                    req.master,
                    reached,
                    address,
                    self.config.word,
                    self.config.boot,
                );
                if self.config.boot.word_ram(address)
                    && !self.c.gate.word.main_blocked()
                    && let Some(end) = self.c.gate.graphics.occupied_until()
                    && select < end
                {
                    (select, dtack) =
                        Crossing::release_edges(t, req.master, cd(self.config.word.select(end)));
                }
                if let Some(effect) = timing.effect
                    && dtack > effect
                {
                    let stretch = dtack - effect;
                    timing.effect = Some(dtack);
                    timing.end = timing.end.map(|end| end.saturating_add(stretch));
                    if let SampleAt::At(edge) = timing.sample {
                        timing.sample = SampleAt::At(edge.saturating_add(stretch));
                    }
                }
                let mut cycle = Transaction::posted(req);
                assert!(cycle.grant(0, timing, charged));
                let slot = usize::from(req.master);
                self.crossings[slot] = Crossing {
                    cycle,
                    address,
                    select,
                    dtack,
                    word: self.c.gate.word,
                };
                sync_mask |= 1 << slot;
                window.grant = Some((req, timing));
            }
        }
    }

    /// Advance Sub 68000 and all CD-side devices (drive/CDD, CDC, PCM, timer, stamp)
    /// up to `(target_cd, target_cut)`.
    #[allow(clippy::too_many_lines)] // Ordered Sub + CD device catch-up state machine.
    fn run_sub_and_devices_to<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        t: &DomainTimebase,
        target_cd: u64,
        target_cut: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        let hooks = exec.exec.hooks();
        let osc_limit = t.align_up(&graphics::OSCILLATOR, target_cut);
        loop {
            let cur = self.next_sub;
            if cur >= target_cd {
                break;
            }

            // Deliver any drive IRQ events strictly before `cur`.
            if self.next_drive_irq_cd(t).is_some_and(|e| e <= cur) {
                let _drive = hooks.scope(Stage::CdDrive);
                let (_, mut periph) = self.split_sub();
                periph.drive_before_play(t, cd(cur))?;
            }

            // Advance active Graphics Stamp (and concurrent Word RAM CDC DMA) up to `cur`
            // so stamp completion IRQ1 is driven before Sub samples IPL at `cur`.
            if self.c.gate.graphics.active() {
                let step_osc = cur.saturating_add(1).min(osc_limit);
                let step_cd = cur.saturating_add(4).min(target_cd);
                let (_, mut periph) = self.split_sub();
                periph.advance_cdc_and_stamp_play(hooks, t, step_cd, step_osc)?;
            }

            // Commit any CDC DMA beat due at or before `cur` if DTEI could fire now.
            if self.c.cdc.dtei_irq_edge().is_some_and(|e| e <= cur) {
                let step_cd = cur.saturating_add(4).min(target_cd);
                let (_, mut periph) = self.split_sub();
                if periph.cdc.destination() == 4 {
                    let _pcm = hooks.scope(Stage::Mix);
                    periph.advance_pcm_and_cdc_wave_play(t, step_cd, step_cd)?;
                } else {
                    let _drive = hooks.scope(Stage::CdDrive);
                    periph.advance_cdc_play(t, step_cd)?;
                }
            }

            // Resolve a pending Sub bus cycle whose effect is due at `cur`.
            if self.c.cycle.pending_effect() == Some(cur) {
                self.catch_up_for_sub_cycle_effect(t, cur)?;
                let cdda_before = self.c.stream.held;
                let pcm_before = self.c.pcm.held;
                let owned_before = self.c.gate.word.main_blocked();
                let sub_rank = MdCd::master_rank(self, sub::SUB);
                self.c
                    .effect(exec, cur, false, sub_rank, &self.config)
                    .map_err(|why| (cd(cur), why.into()))?;
                if !owned_before && self.c.gate.word.main_blocked() {
                    self.c.gate.graphics.release(cur);
                }
                if self.c.stream.held != cdda_before {
                    self.md
                        .change_cdda_deferred(cur, self.config.epoch, self.c.stream.held);
                }
                if self.c.pcm.held != pcm_before {
                    self.md
                        .change_pcm_deferred(cur, self.config.epoch, self.c.pcm.held);
                }
            }

            // Tick gate-array timer and drive IRQ latches at `cur`.
            self.c.gate.tick(cur);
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
            let next_event = self.next_sub_event_cd(t, cur, target_cd);

            // Fast skip cases when Sub cannot execute instructions in `[cur, next_event)`.
            let phase = self.c.cycle.phase();
            let pending_eff = self.c.cycle.pending_effect();
            if phase == RecordPhase::Granted && self.c.cycle.timing().end.is_none() {
                // Check whether Word RAM ownership changed outside `main_effect` (e.g. test hook).
                if !self.c.gate.word.sub_wait(self.c.cycle.req().addr) {
                    self.wake_word(t, cd(cur))?;
                    continue;
                }
                // Stalled on 2M Word RAM while Main owns it: cannot move until Main writes DMNA.
                self.c.lines.ipl.advance(t, &IPL, cd(next_event - 4));
                self.next_sub = next_event;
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
                self.next_sub = jump;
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
                self.next_sub = next_event;
                continue;
            }
            if self.c.gate.granted && reset_settled && ipl_settled && phase == RecordPhase::Idle {
                // Bus granted to Main (`SBRQ` or reset): Sub is paused at current PC.
                self.c.lines.ipl.advance(t, &IPL, cd(next_event - 4));
                self.next_sub = next_event;
                continue;
            }
            if self.c.can_skip() && reset_settled && self.c.gate.drive_irq == 0 {
                // Dormant in `STOP` with no pending IRQ.
                self.c.skip(t, next_event - 4);
                self.next_sub = next_event;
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
                    let (cpu, periph) = self.split_sub();
                    let mut port = SubPlayBus {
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
                self.next_sub = step_end;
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
                let (cpu, periph) = self.split_sub();
                let mut port = SubPlayBus {
                    periph,
                    t: *t,
                    floor: cur,
                    bound: next_event,
                    held: false,
                    error: None,
                };
                let _sub = hooks.scope(Stage::Sub68000);
                let stop = cpu.run(
                    &mut port,
                    &inputs,
                    Limit {
                        until: next_event,
                        steps: u32::MAX,
                    },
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
                    self.next_sub = reached;
                }
                Stop::Dormant => {
                    let at = self.c.cpu.now().max(cur);
                    self.c.cpu.skip_to(at);
                    self.c.lines.stopped = !self.c.cpu.held_in_reset();
                    let reached = at.saturating_add(4).min(next_event);
                    self.c.lines.ipl.advance(t, &IPL, cd(reached - 4));
                    self.next_sub = reached;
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
                    self.next_sub = reached;
                }
            }
        }

        // End-of-slice catch-up for all CD devices to `(target_cd, target_cut)`.
        let (_, mut periph) = self.split_sub();
        periph.catch_up_devices_play(hooks, t, target_cd, target_cd, osc_limit, target_cut)?;
        Ok(())
    }

    /// Earliest CD clock edge strictly inside `(cur, target_cd]` where a timer,
    /// drive IRQ, or CDC DTEI IRQ needs to interrupt Sub.
    fn next_sub_event_cd(&self, t: &DomainTimebase, cur: u64, target_cd: u64) -> u64 {
        let mut bound = target_cd;
        if let Some(timer) = self.c.gate.deadline()
            && timer > cur
        {
            bound = bound.min(timer);
        }
        if let Some(drive_irq_cd) = self.next_drive_irq_cd(t)
            && drive_irq_cd > cur
        {
            bound = bound.min(drive_irq_cd);
        }
        if self.c.gate.graphics.active()
            && let Some(stamp) = self
                .c
                .gate
                .graphics
                .deadline(self.c.gate.word.main_blocked(), self.config.word)
        {
            let stamp_cd = stamp.next_multiple_of(4);
            if stamp_cd > cur {
                bound = bound.min(stamp_cd);
            }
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
    fn next_drive_irq_cd(&self, t: &DomainTimebase) -> Option<u64> {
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

    fn catch_up_for_sub_cycle_effect(
        &mut self,
        t: &DomainTimebase,
        edge: u64,
    ) -> Result<(), (Time, crate::RunFault)> {
        let req = *self.c.cycle.req();
        if matches!(req.kind, CycleKind::Iack | CycleKind::Pin) {
            return Ok(());
        }
        let (_, mut periph) = self.split_sub();
        let address = req.addr & 0xf_ffff;
        match address {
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
                    periph.advance_cdc_and_stamp_play((), t, edge, edge)?;
                } else if need_stamp {
                    periph.advance_stamp_play(t, edge)?;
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
                                periph.advance_stamp_play(t, edge)?;
                            }
                        } else if off == 2 && periph.gate.graphics.active() {
                            periph.advance_cdc_and_stamp_play((), t, edge, edge)?;
                        } else {
                            periph.advance_cdc_play(t, edge)?;
                        }
                    } else if matches!(off, 0x58..=0x66) && periph.gate.graphics.active() {
                        periph.advance_stamp_play(t, edge)?;
                    }
                    if matches!(off, 4..=10 | 0x34..=0x4a | 0x68 | 0x100..=0x1fe) {
                        periph.drive_before_play(t, cd(edge))?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Fast Sub 68000 bus port for Play line slices. Completes eligible cycles
/// strictly before `bound` inline via `Access::Done`, and parks straddling or
/// stalled cycles in `periph.cycle` so state invariants hold at every cut.
struct SubPlayBus<'a> {
    periph: SubPeripherals<'a>,
    t: DomainTimebase,
    floor: u64,
    bound: u64,
    held: bool,
    error: Option<(Time, crate::RunFault)>,
}

impl SubPlayBus<'_> {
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
        let wait = mode.sub_wait(req.addr);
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

impl Bus for SubPlayBus<'_> {
    const OBSERVED: bool = false;
    const COUNT_STEPS: bool = false;

    #[inline]
    #[allow(clippy::too_many_lines)] // Exhaustive Sub 68000 address-space dispatch.
    fn cycle(&mut self, req: &CycleReq) -> Access {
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
                if base_end >= self.bound {
                    return self.grant_deferred(req, at, clocks, Some(base_end), false);
                }
                self.error = Some((cd(base_end), Unknown::ResetFanout.into()));
                return Access::Posted;
            }
            CycleKind::Iack => {
                if base_end >= self.bound {
                    return self.grant_deferred(req, at, clocks, Some(base_end), false);
                }
                let level = u8::try_from((req.addr >> 1) & 7).unwrap();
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

        let address = req.addr & 0xf_ffff;

        // Hot path 1: PRG RAM ($00000..$7FFFF)
        if address < 0x80000 {
            if base_end >= self.bound {
                return self.grant_deferred(req, at, clocks, Some(base_end), false);
            }
            if self.periph.cdc.destination() == 5
                && (self.periph.cdc.next.is_some() || self.periph.cdc.grant.is_some())
            {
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
            }
            let word = self
                .periph
                .gate
                .prg(Port::Sub, req, self.periph.ram)
                .expect("Sub PRG RAM access");
            let data = if req.size == Size::Byte {
                u32::from(word.to_be_bytes()[(req.addr & 1) as usize])
            } else {
                u32::from(word)
            };
            return Access::Done(Cycle {
                grant: at,
                sample: SampleAt::None,
                effect: base_end,
                end: base_end,
                data,
                status: CycleStatus::Ok,
            });
        }

        // Hot path 2: Word RAM ($80000..$DFFFF)
        if address < 0xe0000 {
            let mut woke_irq = false;
            let need_stamp = self.periph.gate.graphics.active();
            let need_cdc = self.periph.cdc.destination() == 7
                && (self.periph.cdc.next.is_some() || self.periph.cdc.grant.is_some());
            if need_stamp || need_cdc {
                let res = if need_stamp && need_cdc {
                    self.periph.advance_cdc_and_stamp_play((), &self.t, at, at)
                } else if need_stamp {
                    self.periph.advance_stamp_play(&self.t, at)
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
                return self.grant_deferred(req, at, clocks, None, true);
            }
            if end >= self.bound {
                return self.grant_deferred(req, at, clocks, Some(end), true);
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
                match self
                    .periph
                    .pcm
                    .access(req, base_end, false, 0, self.periph.wave)
                {
                    Ok(w) => w,
                    Err(why) => {
                        self.error = Some((cd(base_end), why.into()));
                        return Access::Posted;
                    }
                }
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
                if !was && self.periph.cdc.irq() {
                    self.periph.gate.latch_cdc_irq();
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
                    self.periph.stream.fade =
                        if self.periph.stream.gain == self.periph.cdd.gain_target {
                            None
                        } else {
                            first.checked_next_multiple_of(DriveClock::SAMPLE_EDGES)
                        };
                }
                if self.periph.gate.drive_irq != 0 {
                    self.bound = base_end;
                }
                res
            }
            0xf8058..=0xf8067 => {
                if self.periph.gate.graphics.active() {
                    match self.periph.advance_stamp_play(&self.t, base_end) {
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
                if self.periph.gate.graphics.active()
                    && let Some(stamp) = self.periph.stamp_deadline()
                {
                    let stamp_cd = stamp.next_multiple_of(4);
                    if stamp_cd < self.bound {
                        self.bound = stamp_cd.max(base_end);
                    }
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
                    self.periph
                        .cdd
                        .reset(self.periph.config.media(self.periph.inserted));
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
                                .advance_stamp_play(&self.t, base_end)
                                .map(|s| irq.into_iter().chain(s).max()),
                            other => other,
                        }
                    } else if self.periph.gate.graphics.active() {
                        self.periph
                            .advance_cdc_and_stamp_play((), &self.t, base_end, base_end)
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
                let res = match self.periph.gate.register(Port::Sub, off, req, base_end) {
                    Ok(w) => w,
                    Err(why) => {
                        self.error = Some((cd(base_end), why.into()));
                        return Access::Posted;
                    }
                };
                if !owned_before && self.periph.gate.word.main_blocked() {
                    self.periph.gate.graphics.release(base_end);
                    if self.periph.gate.graphics.active()
                        && let Some(stamp) = self.periph.stamp_deadline()
                    {
                        let stamp_cd = stamp.next_multiple_of(4);
                        if stamp_cd < self.bound {
                            self.bound = stamp_cd.max(base_end);
                        }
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
        Access::Done(Cycle {
            grant: at,
            sample: SampleAt::None,
            effect: base_end,
            end: base_end,
            data,
            status: CycleStatus::Ok,
        })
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
