// SPDX-License-Identifier: MPL-2.0
//! Standalone Lynx execution, field output, and debugger methods.

use alloc::vec::Vec;
use core::convert::Infallible;

use top_bus::{
    Observer,
    av::{
        Aperture, AudioSink, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, SourceId,
        VideoStandard,
    },
};
use top_mikey::{AudioDebugView, Lcd, MikeyDebugView, UartDebugView};
use top_state::Slot;
use top_suzy::SuzyDebugView;
use top_time::Time;

use super::{
    Lynx, Machine,
    audio::PcmCapture,
    board::{ObserveOpts, TABLE, Target},
    debug::{
        LynxCartDebugView, LynxCpuDebugView, LynxMapDebugView, LynxMappedTarget, LynxMixerDebugView,
    },
    mutation::{
        DebugRegister, LynxMemoryChange, LynxMemorySpace, LynxMemoryWrite, LynxMutationError,
        LynxRegisterChange,
    },
    video::LynxRetain,
};
use crate::{
    Inspect, Play, Rewind, RuleMatch, RunOutcome, System,
    exec::{Composition, DebugHistory, Execution, Pass, RunMark, flatten, site_order, take_ties},
};

pub const FIELD_MAX: u64 = 400_000;

/// The target selected once for this field. Retain the same value across
/// debugger stops and pass its target to the next run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LynxField {
    pub start: Time,
    pub target: Time,
    predicted: bool,
    opened_on_edge: bool,
    retime: u64,
    index: u64,
    start_cut: Option<FieldCut>,
}

impl LynxField {
    pub(super) fn video_origin(self) -> u64 {
        match self.start_cut {
            Some(cut) => self.start.edge.saturating_sub(cut.offset),
            None => self.start.edge,
        }
    }
}

impl System<Lynx> {
    /// Run with ADR-0013 exclusive cuts. The caller can waive the pending
    /// rules reported by this run once through `inspect.resume.replace`.
    pub fn run_lynx_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            &mut (),
            None,
            ObserveOpts::default(),
        )
    }

    /// Run with ADR-0013 exclusive cuts while capturing rewindable canonical
    /// `SourceId::LynxLcd` video spans.
    pub fn run_lynx_stoppable_with_video<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            video,
            None,
            ObserveOpts::default(),
        )
    }

    /// Publish the PCM interval retained by the stoppable run.
    pub fn run_lynx_stoppable_with_audio<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            &mut (),
            Some(sink),
            ObserveOpts::default(),
        )
    }

    /// Publish both canonical video spans and the retained PCM interval for
    /// a stoppable debugger run.
    pub fn run_lynx_stoppable_with_av<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            video,
            Some(sink),
            ObserveOpts::default(),
        )
    }

    /// Publish canonical video and audio, with optional Mikey timer and palette
    /// observations sent through the same observer as the debugger rules.
    #[allow(clippy::too_many_arguments)] // The AV sinks and Mikey subscription are independent.
    pub fn run_lynx_stoppable_with_mikey<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
        observe_mikey: bool,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            video,
            Some(sink),
            ObserveOpts {
                mikey: observe_mikey,
                events: false,
            },
        )
    }

    /// Publish canonical video and audio, with optional Mikey panel and event-viewer
    /// observations routed through the single shared observer (`#421`, `#424`).
    #[allow(clippy::too_many_arguments)] // The AV sinks and observation toggles are independent.
    pub fn run_lynx_stoppable_observed<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
        observe_mikey: bool,
        observe_events: bool,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            video,
            Some(sink),
            ObserveOpts {
                mikey: observe_mikey,
                events: observe_events,
            },
        )
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Keep the staging and replay transaction in one scope.
    fn run_lynx_stop<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        audio: Option<&mut dyn AudioSink>,
        observe: ObserveOpts,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        let from = self.cut();
        if Lynx::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| endpoint.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }

        if let Some(history) = inspect.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                inspect.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                inspect.resume.clear();
            }
        }
        let entry = RunMark::take(inspect);
        let video_mark = video.mark();
        if audio.is_some() {
            let first = self.machine.sys.bus.mixer.index();
            self.machine.sys.bus.pcm.arm(first);
        }
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, target, &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_exact_matches();
        self.machine
            .sys
            .run_with_video_observed(&mut run, from.edge, video, observe);

        let cut = Time::lynx(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut run.requests, cut.edge, &mut ties);
        if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            video.resume(video_mark);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                self.machine.sys.bus.pcm.discard();
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retain = Execution::new_reference(run.exec, cut, &TABLE);
            retain.pass = Pass::Retain;
            retain.from = from.edge;
            retain.with_exact_matches();
            self.machine
                .sys
                .run_with_video_observed(&mut retain, from.edge, video, observe);
            take_ties(&mut retain.requests, cut.edge, &mut ties);
        }
        self.machine.set_cut(cut);

        // Steal retained PCM before the tie probe runs one tick past the cut.
        let stolen = audio.is_some().then(|| self.machine.sys.bus.pcm.steal());

        // A probe due at the returned frontier must be reported without
        // publishing its effects, host inputs, counters, video spans, or observer events.
        let inspect = run.exec;
        if let Err(error) = self.save(endpoint) {
            entry.restore(inspect);
            video.resume(video_mark);
            self.machine.sys.bus.pcm.discard();
            let error = top_state::load(&mut self.machine, recovery)
                .err()
                .unwrap_or(error);
            return RunOutcome::StateError(error);
        }
        let mark = RunMark::take(inspect);
        self.machine.begin_provisional();
        let mut test = Execution::new_reference(inspect, Time::lynx(cut.edge + 1), &TABLE);
        test.pass = Pass::Ties;
        test.from = cut.edge;
        test.with_exact_matches();
        self.machine
            .sys
            .run_with_video(&mut test, cut.edge, &mut ());
        take_ties(&mut test.requests, cut.edge, &mut ties);
        mark.restore(test.exec);
        if let Err(error) = top_state::load(&mut self.machine, endpoint) {
            entry.restore(test.exec);
            video.resume(video_mark);
            self.machine.sys.bus.pcm.discard();
            let error = top_state::load(&mut self.machine, recovery)
                .err()
                .unwrap_or(error);
            return RunOutcome::StateError(error);
        }

        if let (Some(sink), Some((first, frames))) = (audio, stolen) {
            PcmCapture::publish(first, &frames, sink);
        }

        let inspect = test.exec;
        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            inspect.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}

impl System<Lynx> {
    /// Physical DRAM range populated by the direct loader at power-on.
    #[must_use]
    pub fn lynx_bll_dram_range(&self) -> core::ops::Range<usize> {
        self.machine.sys.bus.bll_dram_range()
    }

    /// Side-effect-free 65SC02 CPU registers, hold/sleep status, and IRQ line snapshot.
    #[must_use]
    pub fn lynx_cpu_debug(&self) -> LynxCpuDebugView {
        let machine = &self.machine.sys;
        LynxCpuDebugView {
            model: machine.parameters.config.model,
            registers: machine.cpu.registers(),
            held: machine.cpu.was_held(),
            in_flight_address: machine.cpu.in_flight_address(),
            sleeping: machine.bus.mikey.sleeping(),
            irq_low: machine.bus.mikey.irq(),
        }
    }

    /// Grant tick of the currently in-flight 65SC02 bus cycle, if any, without side effects.
    #[must_use]
    pub fn lynx_in_flight_grant(&self) -> Option<u64> {
        self.machine.sys.cpu.in_flight_grant()
    }

    /// Side-effect-free view of the full 64 KiB physical DRAM (`$0000..=$FFFF`),
    /// bypassing `MAPCTL` overlays.
    #[must_use]
    pub fn lynx_dram(&self) -> &[u8] {
        self.machine.sys.bus.dram.bytes()
    }

    /// Read one physical DRAM byte (`$0000..=$FFFF`) without side effects.
    #[must_use]
    pub fn lynx_peek_dram(&self, address: u16) -> u8 {
        self.machine.sys.bus.dram.bytes()[usize::from(address)]
    }

    /// Copy physical DRAM bytes starting at `start` (wrapping at 16 bits) without side effects.
    pub fn lynx_peek_dram_slice(&self, start: u16, out: &mut [u8]) {
        let dram = self.machine.sys.bus.dram.bytes();
        let mut addr = start;
        for slot in out {
            *slot = dram[usize::from(addr)];
            addr = addr.wrapping_add(1);
        }
    }

    /// Resolve which hardware target `MAPCTL` currently maps at `address`.
    #[must_use]
    pub const fn lynx_decode_address(&self, address: u16) -> LynxMappedTarget {
        match self.machine.sys.bus.board.decode(address) {
            Target::Ram => LynxMappedTarget::Dram,
            Target::Rom => LynxMappedTarget::BootRom,
            Target::Map => LynxMappedTarget::MapCtl,
            Target::Mikey => LynxMappedTarget::Mikey,
            Target::Suzy => LynxMappedTarget::Suzy,
        }
    }

    /// Side-effect-free `MAPCTL` and bus-arbitration snapshot.
    #[must_use]
    pub const fn lynx_map_debug(&self) -> LynxMapDebugView {
        let bus = &self.machine.sys.bus;
        let map = bus.board.map;
        let readback = if bus.model.lynx_ii() {
            (map | 0x70) ^ 0x80
        } else {
            map
        };
        LynxMapDebugView {
            mapctl_latch: map,
            mapctl_readback: readback,
            map_written: bus.board.map_written,
            page_row: bus.board.row,
            next_fetch: bus.board.next_fetch,
            bus_until: bus.board.bus_until,
            fields: bus.board.fields,
        }
    }

    /// Side-effect-free Mikey register peek (`$FD00 + reg`) regardless of `MAPCTL`.
    /// Never pops `SERDAT`, never decrements the EEPROM busy counter, and never
    /// advances timer or prescaler phase.
    #[must_use]
    pub fn lynx_peek_mikey(&self, reg: u8) -> u8 {
        let bus = &self.machine.sys.bus;
        if matches!(reg, 0x20..=0x50) {
            bus.audio.read(reg)
        } else {
            bus.mikey.read(reg, true, bus.cart.audin_out())
        }
    }

    /// Side-effect-free Suzy register peek (`$FC00 + reg`) regardless of `MAPCTL`.
    /// Never latches `UNSAFE` and never advances the `74HC4040` cartridge ripple counter.
    #[must_use]
    pub fn lynx_peek_suzy(&self, reg: u8) -> u8 {
        let bus = &self.machine.sys.bus;
        if matches!(reg, 0xb2 | 0xb3) {
            bus.cart.peek(reg - 0xb2)
        } else {
            bus.suzy.peek(reg)
        }
    }

    /// Side-effect-free read of the 512-byte boot ROM image, when mounted.
    #[must_use]
    pub fn lynx_peek_boot_rom(&self) -> Option<&[u8; 512]> {
        self.machine.sys.bus.boot.as_ref().map(|boot| &boot.bytes)
    }

    /// Side-effect-free Mikey timers, prescaler, IRQs, GPIO, LCD, and UART snapshot.
    #[must_use]
    pub fn lynx_mikey_debug(&self) -> MikeyDebugView {
        self.machine.sys.bus.mikey.debug_view()
    }

    /// Side-effect-free Mikey LFSR audio channels and Lynx II stereo mixer snapshot.
    #[must_use]
    pub fn lynx_audio_debug(&self) -> AudioDebugView {
        self.machine.sys.bus.audio.debug_view()
    }

    /// Side-effect-free `ComLynx` UART snapshot (never pops `SERDAT`).
    #[must_use]
    pub fn lynx_uart_debug(&self) -> UartDebugView {
        self.machine.sys.bus.mikey.uart_debug_view()
    }

    /// Side-effect-free exact rational 48 kHz mixer state snapshot.
    #[must_use]
    pub const fn lynx_mixer_debug(&self) -> LynxMixerDebugView {
        let mixer = &self.machine.sys.bus.mixer;
        LynxMixerDebugView {
            index: mixer.index(),
            at: mixer.at(),
            phase_rem: mixer.phase_rem(),
            partial_area: mixer.partial_area(),
            stems: mixer.stems(),
            weights: mixer.weights(),
        }
    }

    /// Side-effect-free Suzy registers, math unit, sprite engine, and pen table snapshot.
    /// Never latches `UNSAFE`.
    #[must_use]
    pub fn lynx_suzy_debug(&self) -> SuzyDebugView {
        self.machine.sys.bus.suzy.debug_view()
    }

    /// Side-effect-free cartridge bus (`74HC164`/`74HC4040`) and EEPROM snapshot.
    #[must_use]
    pub fn lynx_cart_debug(&self) -> LynxCartDebugView {
        let cart = &self.machine.sys.bus.cart;
        let state = cart.state();
        LynxCartDebugView {
            block: state.counter.block,
            offset: state.counter.offset,
            strobe: state.counter.strobe,
            audin: state.counter.audin,
            eeprom_kind: cart.eeprom_kind(),
            eeprom_phase: state.eeprom.phase as u8,
            eeprom_readonly: state.eeprom.readonly,
            eeprom_output_high: state.eeprom.output_high,
            eeprom_busy_polls: state.eeprom.busy_polls,
            eeprom_address: state.eeprom.address,
            rom_len: cart.payload().len(),
            nvram_len: cart.nvram_len(),
            eeprom_len: cart.eeprom_bytes().map_or(0, <[u8]>::len),
            banks: cart.banks(),
        }
    }

    /// Side-effect-free read-only slice of the cartridge ROM payload bytes.
    #[must_use]
    pub fn lynx_cart_rom_bytes(&self) -> &[u8] {
        self.machine.sys.bus.cart.payload()
    }

    /// BLL load address and immutable program bytes, before guest DRAM writes.
    #[must_use]
    pub fn lynx_bll_program(&self) -> Option<(u16, &[u8])> {
        let program = self.machine.sys.bus.bll.as_ref()?;
        Some((program.load_addr, &program.payload))
    }

    /// Byte offsets into [`Self::lynx_cart_rom_bytes`] for each cartridge bank
    /// (`Bank0`, `Bank0A`, `Bank1`, `Bank1A`).
    #[must_use]
    pub const fn lynx_cart_rom_offsets(&self) -> [usize; 4] {
        self.machine.sys.bus.cart.rom_offsets()
    }

    /// Side-effect-free read of cartridge ROM or bank RAM by bank (`0..4`),
    /// page (`0..bank.blocks`), and byte offset within that page.
    ///
    /// Never advances the `74HC4040` ripple counter or clocks EEPROM pins.
    /// Returns the number of bytes copied into `out`, or `None` when the bank
    /// is unused or coordinates are out of range.
    #[must_use]
    pub fn lynx_peek_cart_page(
        &self,
        bank: u8,
        page: u16,
        offset: u16,
        out: &mut [u8],
    ) -> Option<usize> {
        self.machine
            .sys
            .bus
            .cart
            .peek_bank_page(usize::from(bank), page, offset, out)
    }

    /// Side-effect-free read-only slice of cartridge bank RAM / persistent NVRAM (`bank` in `0..4`).
    #[must_use]
    pub fn lynx_cart_bank_ram_bytes(&self, bank: usize) -> Option<&[u8]> {
        self.machine.sys.bus.cart.bank_ram_bytes(bank)
    }

    /// Side-effect-free peek of cartridge port `0` (`RCART0`) or `1` (`RCART1`).
    /// Never advances the `74HC4040` ripple counter or clocks EEPROM pins.
    #[must_use]
    pub fn lynx_peek_cart_port(&self, port: u8) -> u8 {
        if port <= 1 {
            self.machine.sys.bus.cart.peek(port)
        } else {
            0xff
        }
    }
}

impl System<Lynx> {
    /// Monotonic count of admitted mutations and loads, for stale-history checks.
    #[must_use]
    pub const fn lynx_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// Length in bytes of a writable physical space, or `None` when unfitted.
    #[must_use]
    pub fn lynx_writable_memory_len(&self, space: LynxMemorySpace) -> Option<usize> {
        match space {
            LynxMemorySpace::Dram => Some(self.machine.sys.bus.dram.len()),
            LynxMemorySpace::CartNvram => {
                let len = self.machine.sys.bus.cart.nvram_len();
                (len > 0).then_some(len)
            }
            LynxMemorySpace::Eeprom => self.machine.sys.bus.cart.eeprom_bytes().map(<[u8]>::len),
        }
    }

    /// Read a range from a writable physical space without side effects.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Unavailable`] when NVRAM/EEPROM is unfitted, or
    /// [`LynxMutationError::InvalidTarget`] when the range exceeds the space length.
    pub fn lynx_debug_read_memory(
        &self,
        space: LynxMemorySpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, LynxMutationError> {
        let total = self
            .lynx_writable_memory_len(space)
            .ok_or(LynxMutationError::Unavailable)?;
        let start = usize::try_from(offset).map_err(|_| LynxMutationError::InvalidTarget)?;
        let end = start
            .checked_add(len)
            .filter(|&end| end <= total)
            .ok_or(LynxMutationError::InvalidTarget)?;
        match space {
            LynxMemorySpace::Dram => Ok(self.machine.sys.bus.dram.bytes()[start..end].to_vec()),
            LynxMemorySpace::CartNvram => self
                .machine
                .sys
                .bus
                .cart
                .read_nvram_slice(start, len)
                .ok_or(LynxMutationError::InvalidTarget),
            LynxMemorySpace::Eeprom => self
                .machine
                .sys
                .bus
                .cart
                .eeprom_bytes()
                .and_then(|bytes| bytes.get(start..end))
                .map(<[u8]>::to_vec)
                .ok_or(LynxMutationError::Unavailable),
        }
    }

    /// Atomically validate and apply physical memory writes through the `MemBlock`
    /// write barrier. No-op writes are omitted; a batch that changes at least one
    /// byte increments `debug_epoch` once.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Provisional`] at a provisional cut,
    /// [`LynxMutationError::Unavailable`] for absent NVRAM/EEPROM, or
    /// [`LynxMutationError::InvalidTarget`] for out-of-range or overlapping ranges.
    /// Nothing changes on error.
    pub fn lynx_debug_write_memory(
        &mut self,
        writes: &[LynxMemoryWrite],
    ) -> Result<Vec<LynxMemoryChange>, LynxMutationError> {
        if self.machine.canonical().is_err() {
            return Err(LynxMutationError::Provisional);
        }
        let mut touched: Vec<(u8, u64, u64)> = Vec::new();
        for write in writes {
            let total = self
                .lynx_writable_memory_len(write.space)
                .ok_or(LynxMutationError::Unavailable)?;
            if write.bytes.is_empty() {
                continue;
            }
            let total_u64 = u64::try_from(total).map_err(|_| LynxMutationError::InvalidTarget)?;
            let len_u64 =
                u64::try_from(write.bytes.len()).map_err(|_| LynxMutationError::InvalidTarget)?;
            let end = write
                .offset
                .checked_add(len_u64)
                .filter(|&end| end <= total_u64)
                .ok_or(LynxMutationError::InvalidTarget)?;
            let tag = write.space as u8;
            if touched
                .iter()
                .any(|&(v, a, b)| v == tag && write.offset < b && a < end)
            {
                return Err(LynxMutationError::InvalidTarget);
            }
            touched.push((tag, write.offset, end));
        }

        let mut changes = Vec::new();
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            let current =
                self.lynx_debug_read_memory(write.space, write.offset, write.bytes.len())?;
            if current == write.bytes {
                continue;
            }
            changes.push(LynxMemoryChange {
                space: write.space,
                offset: write.offset,
                before: current,
                after: write.bytes.clone(),
            });
        }
        if changes.is_empty() {
            return Ok(changes);
        }

        let bus = &mut self.machine.sys.bus;
        for change in &changes {
            let start =
                usize::try_from(change.offset).map_err(|_| LynxMutationError::InvalidTarget)?;
            let ok = match change.space {
                LynxMemorySpace::Dram => bus.dram.write(start, &change.after),
                LynxMemorySpace::CartNvram => bus.cart.debug_write_nvram(start, &change.after),
                LynxMemorySpace::Eeprom => bus.cart.debug_write_eeprom(start, &change.after),
            };
            if !ok {
                return Err(LynxMutationError::InvalidTarget);
            }
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(changes)
    }

    /// Projected value of one 65SC02 architectural register.
    #[must_use]
    pub fn lynx_debug_register(&self, register: DebugRegister) -> u16 {
        self.machine.sys.cpu.debug_register(register)
    }

    /// True when 65SC02 registers may be poked cleanly at this cut: canonical cut,
    /// CPU awake (not halted by `CPUSLEEP`), standing between instructions, and
    /// no opcode fetch strobe already latched.
    #[must_use]
    pub fn lynx_debug_quiescent(&self) -> bool {
        if self.machine.canonical().is_err() || self.machine.sys.bus.mikey.sleeping() {
            return false;
        }
        if !self.machine.sys.cpu.debug_between_instructions() {
            return false;
        }
        let cut = self.cut().edge;
        self.machine
            .sys
            .cpu
            .in_flight_timing()
            .is_none_or(|timing| timing.effect.is_none_or(|effect| effect >= cut))
    }

    /// Atomically validate and apply 65SC02 register pokes. A register named twice
    /// in one batch takes its last value. No-op batches do not bump `debug_epoch`.
    ///
    /// # Errors
    /// Returns [`LynxMutationError::Provisional`] at a provisional cut,
    /// [`LynxMutationError::Unavailable`] unless [`Self::lynx_debug_quiescent`], or
    /// [`LynxMutationError::InvalidTarget`] for an out-of-range value. Nothing
    /// changes on error.
    pub fn lynx_debug_poke_registers(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<LynxRegisterChange>, LynxMutationError> {
        if self.machine.canonical().is_err() {
            return Err(LynxMutationError::Provisional);
        }
        if !self.lynx_debug_quiescent() {
            return Err(LynxMutationError::Unavailable);
        }
        let mut plan: Vec<(DebugRegister, u16)> = Vec::with_capacity(pokes.len());
        for &(register, value) in pokes {
            let masked = register.masked(value)?;
            match plan.iter_mut().find(|(existing, _)| *existing == register) {
                Some(entry) => entry.1 = masked,
                None => plan.push((register, masked)),
            }
        }
        let mut changes = Vec::new();
        for &(register, after) in &plan {
            let before = self.machine.sys.cpu.debug_register(register);
            if after != before {
                changes.push(LynxRegisterChange {
                    register,
                    before,
                    after,
                });
            }
        }
        if changes.is_empty() {
            return Ok(changes);
        }
        let mut pc_changed = false;
        for change in &changes {
            self.machine
                .sys
                .cpu
                .debug_poke(change.register, u32::from(change.after))?;
            if change.register == DebugRegister::Pc {
                pc_changed = true;
            }
        }
        if pc_changed {
            self.machine.sys.bus.board.row = None;
            self.machine.sys.bus.board.jmp = false;
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(changes)
    }
}

impl System<Lynx> {
    #[must_use]
    pub fn next_frame_cut(&self) -> Time {
        self.lynx_field().target
    }

    /// Index of the next 48 kHz sample on the machine's grid.
    #[must_use]
    pub const fn lynx_pcm_index(&self) -> u64 {
        self.machine.sys.bus.mixer.index()
    }

    /// Period of the steady, reloading Timer 0 -> Timer 2 field chain.
    #[must_use]
    pub fn lynx_steady_field_ticks(&self) -> Option<u64> {
        let mikey = &self.machine.sys.bus.mikey;
        let read = |reg| mikey.read(reg, false, false);
        let horizontal = read(1) & 0x1f;
        let vertical = read(9) & 0x1f;
        if !(0x18..0x1f).contains(&horizontal) || vertical != 0x1f {
            return None;
        }
        let ticks = (u64::from(read(0)) + 1) * (16 << (horizontal & 7)) * (u64::from(read(8)) + 1);
        (ticks <= FIELD_MAX).then_some(ticks)
    }

    /// Predict once, assuming no additional guest register writes.
    #[must_use]
    pub fn lynx_field(&self) -> LynxField {
        let start = self.cut();
        let bus = &self.machine.sys.bus;
        let mut mikey = bus.mikey;
        let opened_on_edge = bus.mikey.predict_field(1) == Some(0);
        mikey.tick_timers();
        let limit = FIELD_MAX.min((u64::MAX - 1) - start.edge);
        let predicted = mikey.predict_field(limit).map(|offset| offset + 1);
        LynxField {
            start,
            target: Time::lynx(start.edge + predicted.unwrap_or(limit)),
            predicted: predicted.is_some(),
            opened_on_edge,
            retime: bus.board.retime,
            index: bus.board.fields,
            start_cut: if opened_on_edge {
                None
            } else {
                bus.mikey
                    .visible_cut()
                    .map(|(raster, offset, line_ticks)| FieldCut {
                        raster: u16::from(raster),
                        offset: u64::from(offset),
                        line_ticks: u64::from(line_ticks),
                    })
            },
        }
    }

    /// Complete a field after running to its retained target.
    #[must_use]
    pub fn lynx_field_info(&self, field: LynxField) -> Option<FieldInfo> {
        (self.cut() == field.target).then(|| {
            let bus = &self.machine.sys.bus;
            FieldInfo {
                index: field.index,
                complete: true,
                aperture: Aperture::FullRaster,
                standard: VideoStandard::Ntsc,
                start: field.start.edge,
                end: field.target.edge,
                parity: Parity::Progressive,
                aligned: field.predicted
                    && field.opened_on_edge
                    && bus.board.retime == field.retime
                    && bus.mikey.predict_field(1) == Some(0),
                start_cut: field.start_cut,
            }
        })
    }

    /// Advance the remaining portion of a selected field and publish its
    /// retained 48 kHz PCM suffix.
    pub fn run_lynx_field(
        &mut self,
        field: LynxField,
        recovery: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<core::convert::Infallible> {
        if self.cut().edge < field.start.edge {
            return RunOutcome::InvalidTarget;
        }
        self.run_lynx_with_audio(field.target, recovery, sink)
    }

    pub fn run_lynx_with_audio(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<core::convert::Infallible> {
        let first = self.machine.sys.bus.mixer.index();
        self.machine.sys.bus.pcm.arm(first);
        let outcome = self.run_until(&mut Play, target, recovery);
        let keep = matches!(outcome, RunOutcome::Reached(_));
        self.machine.sys.bus.pcm.finish(keep, sink);
        outcome
    }
}

impl System<Lynx> {
    /// Side-effect-free inspection of Mikey's LCD DMA, palette, and scanout state.
    #[must_use]
    pub const fn lynx_lcd(&self) -> &Lcd {
        self.machine.sys.bus.mikey.lcd_ref()
    }

    /// Finalize a captured `FieldWriter` at `field.target` into a canonical
    /// `SourceId::LynxLcd` `Field` for `VID2` digests and presentation.
    #[must_use]
    pub fn finish_lynx_field<'a>(
        &self,
        field: LynxField,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        let info = self.lynx_field_info(field)?;
        Some(writer.finish_source(info, SourceId::LynxLcd, field.video_origin()))
    }

    /// Advance in `Play` mode to `target`, emitting canonical timed colour
    /// spans on `SourceId::LynxLcd`.
    pub fn run_lynx_until_video(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Lynx::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        self.machine.begin_provisional();
        let mut exec = Play;
        let mut run = Execution::new_reference(&mut exec, target, &TABLE);
        self.machine.sys.run_with_video(&mut run, from.edge, video);
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    /// Advance in `Play` mode to `target`, publishing canonical video spans
    /// and retained PCM samples.
    pub fn run_lynx_with_av(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        let first = self.machine.sys.bus.mixer.index();
        self.machine.sys.bus.pcm.arm(first);
        let outcome = self.run_lynx_until_video(target, recovery, video);
        let keep = matches!(outcome, RunOutcome::Reached(_));
        self.machine.sys.bus.pcm.finish(keep, audio);
        outcome
    }

    /// Advance the remaining portion of a selected `LynxField`, publishing
    /// canonical `SourceId::LynxLcd` video spans and retained PCM samples.
    pub fn run_lynx_field_av(
        &mut self,
        field: LynxField,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        if self.cut().edge < field.start.edge {
            return RunOutcome::InvalidTarget;
        }
        self.run_lynx_with_av(field.target, recovery, video, audio)
    }
}
