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
    Lynx, LynxDebugExt, LynxRunExt, Machine,
    audio::PcmCapture,
    board::{ObserveOpts, TABLE, Target},
    debug::{
        LynxCartDebugView, LynxCpuDebugView, LynxMapDebugView, LynxMappedTarget, LynxMixerDebugView,
    },
    mutation::{
        DebugRegister, LynxMemoryChange, LynxMemorySpace, LynxMemoryWrite, LynxMutationError,
        LynxRegisterChange,
    },
    owner::KEY,
    video::LynxRetain,
};
use crate::{
    Composition, Execution, Inspect, Play, Rewind, RuleMatch, RunFault, RunOutcome, StopRequest,
    System,
    run::{Pass, Receipts, StopPlan, StopWorkspace, run_stoppable, site_order},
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

impl LynxRunExt for System<Lynx> {
    fn run_lynx_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        stoppable(
            self,
            inspect,
            target,
            recovery,
            endpoint,
            &mut (),
            None,
            ObserveOpts::default(),
        )
    }

    fn run_lynx_stoppable_with_video<O, R, V>(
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
        stoppable(
            self,
            inspect,
            target,
            recovery,
            endpoint,
            video,
            None,
            ObserveOpts::default(),
        )
    }

    fn run_lynx_stoppable_with_audio<O, R>(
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
        stoppable(
            self,
            inspect,
            target,
            recovery,
            endpoint,
            &mut (),
            Some(sink),
            ObserveOpts::default(),
        )
    }

    fn run_lynx_stoppable_with_av<O, R, V>(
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
        stoppable(
            self,
            inspect,
            target,
            recovery,
            endpoint,
            video,
            Some(sink),
            ObserveOpts::default(),
        )
    }

    fn run_lynx_stoppable_with_mikey<O, R, V>(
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
        stoppable(
            self,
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

    fn run_lynx_stoppable_observed<O, R, V>(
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
        stoppable(
            self,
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

    fn next_frame_cut(&self) -> Time {
        self.lynx_field().target
    }

    fn lynx_pcm_index(&self) -> u64 {
        self.machine().bus.mixer.index()
    }

    fn lynx_steady_field_ticks(&self) -> Option<u64> {
        let mikey = &self.machine().bus.mikey;
        let read = |reg| mikey.read(reg, false, false);
        let horizontal = read(1) & 0x1f;
        let vertical = read(9) & 0x1f;
        if !(0x18..0x1f).contains(&horizontal) || vertical != 0x1f {
            return None;
        }
        let ticks = (u64::from(read(0)) + 1) * (16 << (horizontal & 7)) * (u64::from(read(8)) + 1);
        (ticks <= FIELD_MAX).then_some(ticks)
    }

    fn lynx_field(&self) -> LynxField {
        let start = self.cut();
        let bus = &self.machine().bus;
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

    fn lynx_field_info(&self, field: LynxField) -> Option<FieldInfo> {
        (self.cut() == field.target).then(|| {
            let bus = &self.machine().bus;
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

    fn run_lynx_field(
        &mut self,
        field: LynxField,
        recovery: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        if self.cut().edge < field.start.edge {
            return RunOutcome::InvalidTarget;
        }
        self.run_lynx_with_audio(field.target, recovery, sink)
    }

    fn run_lynx_with_audio(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        self.access(&KEY).with_auxiliary(arm_pcm);
        let outcome = self.run_until(&mut Play, target, recovery);
        let keep = matches!(outcome, RunOutcome::Reached(_));
        self.access(&KEY)
            .with_auxiliary(|machine| machine.bus.pcm.finish(keep, sink));
        outcome
    }

    fn lynx_lcd(&self) -> &Lcd {
        self.machine().bus.mikey.lcd_ref()
    }

    fn finish_lynx_field<'a>(
        &self,
        field: LynxField,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        let info = self.lynx_field_info(field)?;
        Some(writer.finish_source(info, SourceId::LynxLcd, field.video_origin()))
    }

    fn run_lynx_until_video(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Lynx::reference_bounds(self.machine(), from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| recovery.check(self.state()))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        let mut access = self.access(&KEY);
        let mut pass = access.begin_pass();
        let mut exec = Play;
        let mut run = Execution::new_reference(&mut exec, target, &TABLE);
        pass.machine_mut()
            .run_with_video(&mut run, from.edge, video);
        pass.commit(target);
        RunOutcome::Reached(target)
    }

    fn run_lynx_with_av(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        self.access(&KEY).with_auxiliary(arm_pcm);
        let outcome = self.run_lynx_until_video(target, recovery, video);
        let keep = matches!(outcome, RunOutcome::Reached(_));
        self.access(&KEY)
            .with_auxiliary(|machine| machine.bus.pcm.finish(keep, audio));
        outcome
    }

    fn run_lynx_field_av(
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

impl LynxDebugExt for System<Lynx> {
    fn lynx_bll_dram_range(&self) -> core::ops::Range<usize> {
        self.machine().bus.bll_dram_range()
    }

    fn lynx_cpu_debug(&self) -> LynxCpuDebugView {
        let machine = self.machine();
        LynxCpuDebugView {
            model: machine.parameters.config.model,
            registers: machine.cpu.registers(),
            held: machine.cpu.was_held(),
            in_flight_address: machine.cpu.in_flight_address(),
            sleeping: machine.bus.mikey.sleeping(),
            irq_low: machine.bus.mikey.irq(),
        }
    }

    fn lynx_in_flight_grant(&self) -> Option<u64> {
        self.machine().cpu.in_flight_grant()
    }

    fn lynx_dram(&self) -> &[u8] {
        self.machine().bus.dram.bytes()
    }

    fn lynx_peek_dram(&self, address: u16) -> u8 {
        self.machine().bus.dram.bytes()[usize::from(address)]
    }

    fn lynx_peek_dram_slice(&self, start: u16, out: &mut [u8]) {
        let dram = self.machine().bus.dram.bytes();
        let mut addr = start;
        for slot in out {
            *slot = dram[usize::from(addr)];
            addr = addr.wrapping_add(1);
        }
    }

    fn lynx_decode_address(&self, address: u16) -> LynxMappedTarget {
        match self.machine().bus.board.decode(address) {
            Target::Ram => LynxMappedTarget::Dram,
            Target::Rom => LynxMappedTarget::BootRom,
            Target::Map => LynxMappedTarget::MapCtl,
            Target::Mikey => LynxMappedTarget::Mikey,
            Target::Suzy => LynxMappedTarget::Suzy,
        }
    }

    fn lynx_map_debug(&self) -> LynxMapDebugView {
        let bus = &self.machine().bus;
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

    fn lynx_peek_mikey(&self, reg: u8) -> u8 {
        let bus = &self.machine().bus;
        if matches!(reg, 0x20..=0x50) {
            bus.audio.read(reg)
        } else {
            bus.mikey.read(reg, true, bus.cart.audin_out())
        }
    }

    fn lynx_peek_suzy(&self, reg: u8) -> u8 {
        let bus = &self.machine().bus;
        if matches!(reg, 0xb2 | 0xb3) {
            bus.cart.peek(reg - 0xb2)
        } else {
            bus.suzy.peek(reg)
        }
    }

    fn lynx_peek_boot_rom(&self) -> Option<&[u8; 512]> {
        self.machine().bus.boot.as_ref().map(|boot| &boot.bytes)
    }

    fn lynx_mikey_debug(&self) -> MikeyDebugView {
        self.machine().bus.mikey.debug_view()
    }

    fn lynx_audio_debug(&self) -> AudioDebugView {
        self.machine().bus.audio.debug_view()
    }

    fn lynx_uart_debug(&self) -> UartDebugView {
        self.machine().bus.mikey.uart_debug_view()
    }

    fn lynx_mixer_debug(&self) -> LynxMixerDebugView {
        let mixer = &self.machine().bus.mixer;
        LynxMixerDebugView {
            index: mixer.index(),
            at: mixer.at(),
            phase_rem: mixer.phase_rem(),
            partial_area: mixer.partial_area(),
            stems: mixer.stems(),
            weights: mixer.weights(),
        }
    }

    fn lynx_suzy_debug(&self) -> SuzyDebugView {
        self.machine().bus.suzy.debug_view()
    }

    fn lynx_cart_debug(&self) -> LynxCartDebugView {
        let cart = &self.machine().bus.cart;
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

    fn lynx_cart_rom_bytes(&self) -> &[u8] {
        self.machine().bus.cart.payload()
    }

    fn lynx_bll_program(&self) -> Option<(u16, &[u8])> {
        let program = self.machine().bus.bll.as_ref()?;
        Some((program.load_addr, &program.payload))
    }

    fn lynx_cart_rom_offsets(&self) -> [usize; 4] {
        self.machine().bus.cart.rom_offsets()
    }

    fn lynx_peek_cart_page(
        &self,
        bank: u8,
        page: u16,
        offset: u16,
        out: &mut [u8],
    ) -> Option<usize> {
        self.machine()
            .bus
            .cart
            .peek_bank_page(usize::from(bank), page, offset, out)
    }

    fn lynx_cart_bank_ram_bytes(&self, bank: usize) -> Option<&[u8]> {
        self.machine().bus.cart.bank_ram_bytes(bank)
    }

    fn lynx_peek_cart_port(&self, port: u8) -> u8 {
        if port <= 1 {
            self.machine().bus.cart.peek(port)
        } else {
            0xff
        }
    }

    fn lynx_debug_epoch(&self) -> u64 {
        self.debug_epoch()
    }

    fn lynx_writable_memory_len(&self, space: LynxMemorySpace) -> Option<usize> {
        match space {
            LynxMemorySpace::Dram => Some(self.machine().bus.dram.len()),
            LynxMemorySpace::CartNvram => {
                let len = self.machine().bus.cart.nvram_len();
                (len > 0).then_some(len)
            }
            LynxMemorySpace::Eeprom => self.machine().bus.cart.eeprom_bytes().map(<[u8]>::len),
        }
    }

    fn lynx_debug_read_memory(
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
            LynxMemorySpace::Dram => Ok(self.machine().bus.dram.bytes()[start..end].to_vec()),
            LynxMemorySpace::CartNvram => self
                .machine()
                .bus
                .cart
                .read_nvram_slice(start, len)
                .ok_or(LynxMutationError::InvalidTarget),
            LynxMemorySpace::Eeprom => self
                .machine()
                .bus
                .cart
                .eeprom_bytes()
                .and_then(|bytes| bytes.get(start..end))
                .map(<[u8]>::to_vec)
                .ok_or(LynxMutationError::Unavailable),
        }
    }

    fn lynx_debug_write_memory(
        &mut self,
        writes: &[LynxMemoryWrite],
    ) -> Result<Vec<LynxMemoryChange>, LynxMutationError> {
        if self.state().canonical().is_err() {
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

        self.access(&KEY).edit_with(
            |_| LynxMutationError::Provisional,
            |machine| {
                let bus = &mut machine.bus;
                for change in &changes {
                    let start = usize::try_from(change.offset)
                        .map_err(|_| LynxMutationError::InvalidTarget)?;
                    let ok = match change.space {
                        LynxMemorySpace::Dram => bus.dram.write(start, &change.after),
                        LynxMemorySpace::CartNvram => {
                            bus.cart.debug_write_nvram(start, &change.after)
                        }
                        LynxMemorySpace::Eeprom => {
                            bus.cart.debug_write_eeprom(start, &change.after)
                        }
                    };
                    if !ok {
                        return Err(LynxMutationError::InvalidTarget);
                    }
                }
                Ok(((), true))
            },
        )?;
        Ok(changes)
    }

    fn lynx_debug_register(&self, register: DebugRegister) -> u16 {
        self.machine().cpu.debug_register(register)
    }

    fn lynx_debug_quiescent(&self) -> bool {
        if self.state().canonical().is_err() || self.machine().bus.mikey.sleeping() {
            return false;
        }
        if !self.machine().cpu.debug_between_instructions() {
            return false;
        }
        let cut = self.cut().edge;
        self.machine()
            .cpu
            .in_flight_timing()
            .is_none_or(|timing| timing.effect.is_none_or(|effect| effect >= cut))
    }

    fn lynx_debug_poke_registers(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<LynxRegisterChange>, LynxMutationError> {
        if self.state().canonical().is_err() {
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
            let before = self.machine().cpu.debug_register(register);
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
        self.access(&KEY).edit_with(
            |_| LynxMutationError::Provisional,
            |machine| {
                let mut pc_changed = false;
                for change in &changes {
                    machine
                        .cpu
                        .debug_poke(change.register, u32::from(change.after))?;
                    if change.register == DebugRegister::Pc {
                        pc_changed = true;
                    }
                }
                if pc_changed {
                    machine.bus.board.row = None;
                    machine.bus.board.jmp = false;
                }
                Ok(((), true))
            },
        )?;
        Ok(changes)
    }
}

/// The six stoppable entries, on the kernel's standard driver. The board has
/// one reference domain and announces no boundary past a pass, so an empty
/// receipt store only selects matching of resumed probes against every rule.
#[allow(clippy::too_many_arguments)] // The slots, sinks and observation toggles are independent.
fn stoppable<'a, O, R, V>(
    system: &mut System<Lynx>,
    inspect: &mut Inspect<O>,
    target: Time,
    recovery: &mut Slot<Machine>,
    endpoint: &mut Slot<Machine>,
    video: &'a mut V,
    audio: Option<&'a mut (dyn AudioSink + 'a)>,
    observe: ObserveOpts,
) -> RunOutcome<R>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    V: LynxRetain,
{
    let outcome = run_stoppable(
        system,
        &KEY,
        inspect,
        target,
        StopWorkspace {
            recovery,
            equality: endpoint,
            receipts: Some(&mut Receipts::new()),
        },
        &mut OutputPlan {
            video,
            audio,
            observe,
            retained: None,
        },
    );
    if !matches!(outcome, RunOutcome::Reached(_) | RunOutcome::Stopped { .. }) {
        system
            .access(&KEY)
            .with_auxiliary(|machine| machine.bus.pcm.discard());
    }
    outcome
}

struct OutputPlan<'a, V> {
    video: &'a mut V,
    audio: Option<&'a mut dyn AudioSink>,
    observe: ObserveOpts,
    /// PCM of the retained prefix, held back until the cut is accepted.
    retained: Option<(u64, Vec<[i16; 2]>)>,
}

impl<O, R, V> StopPlan<Lynx, O, R> for OutputPlan<'_, V>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    V: LynxRetain,
{
    type OutputMark = V::Mark;

    fn mark_output(&mut self) -> V::Mark {
        self.video.mark()
    }

    fn rewind_output(&mut self, mark: &V::Mark) {
        self.video.resume(*mark);
    }

    fn execute(
        &mut self,
        machine: &mut Machine,
        run: &mut Execution<'_, Inspect<O>>,
        from: Time,
        _target: Time,
    ) -> Result<(), (Time, RunFault)> {
        if run.pass() == Pass::Ties {
            // The probe runs one tick past the cut and publishes nothing, so
            // take the retained PCM before it.
            self.retained = self.audio.is_some().then(|| machine.bus.pcm.steal());
            machine.run_with_video(run, from.edge, &mut ());
            return Ok(());
        }
        if self.audio.is_some() && run.pass() == Pass::Armed {
            arm_pcm(machine);
        }
        machine.run_with_video_observed(run, from.edge, self.video, self.observe);
        Ok(())
    }

    fn equality_target(&self, _: &Machine, cut: Time) -> Option<Time> {
        Some(Time::lynx(cut.edge + 1))
    }

    fn finish_stops(&mut self, _: &Machine, _: Time, _: Time, stops: &mut Vec<StopRequest<R>>) {
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
    }

    fn publish(&mut self, _: &mut Machine, _: Time) {
        if let (Some(sink), Some((first, frames))) =
            (self.audio.as_deref_mut(), self.retained.take())
        {
            PcmCapture::publish(first, &frames, sink);
        }
    }
}

/// Keep the PCM of the coming run from the next sample on.
fn arm_pcm(machine: &mut Machine) {
    let first = machine.bus.mixer.index();
    machine.bus.pcm.arm(first);
}
