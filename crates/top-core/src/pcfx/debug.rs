// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free memory and I/O inspection, native bus tracing and
//! exclusive ADR-0013 discovery/retention. Neither a trace nor an output arena
//! belongs to the machine image.

use alloc::vec::Vec;
use core::convert::Infallible;

use top_bus::{
    Apply, Class, CycleKind, CycleStatus, Flow, InputKind, Observer, PcfxProbeContext,
    PcfxRetirement, PcfxStorage, PcfxStorageWrite, ProbeEvent, Reservation, Size, SourceId,
};
use top_state::Slot;
use top_time::Time;
use top_v810::{Beat, BusState, Exception, ExceptionKind, Retirement, Space, Width};

use super::{
    Pcfx, PcfxMachine, PcfxOutput, PcfxSaveStore, Q,
    bus::Receipt,
    machine::{CPU, KING, TABLE},
};
use crate::{
    Composition, Exec, Execution, Inspect, Rewind, RuleMatch, RunOutcome, StopSite, System,
    exec::{DebugHistory, Hit, Pass, RunMark, flatten, site_order, take_ties},
};

/// Local observer master ID of the V810.
pub const PCFX_CPU_MASTER: u8 = CPU;

/// Resource IDs for issue grants and applications. Memory aliases of I/O
/// ports remain memory accesses in the trace.
pub const MEMORY: u16 = 0x4600;
pub const IO: u16 = 0x4601;
/// CPU exception entry. `addr` is the saved PC, `written` is the exception
/// code, and `sampled` is the vector, or zero for a fatal exception.
pub const CPU_EXCEPTION: u16 = 0x4602;
pub const STRING_PROGRESS: u16 = 0x4603;
/// IRQ pin changes. `sampled` holds the raw board source bits and `written`
/// is the CPU's presented level plus one, or zero when no IRQ is presented.
pub const IRQ_LINES: u16 = 0x4604;
pub const FIELD_WRAP: u16 = 0x4605;
pub const VIDEO_TIMING: u16 = 0x4606;

/// Byte ACK and word writes by the KING SCSI DMA initiator.
pub const SCSI_DMA_ACK_LOW: u16 = 0x4607;
pub const SCSI_DMA_ACK_HIGH: u16 = 0x4608;
pub const SCSI_DMA_KRAM: u16 = 0x4609;
/// Each PCM pair (including mute) delivered by the drive to the SoundBox.
pub const CDDA_PAIR: u16 = 0x460a;
/// KING ADPCM words delivered to the SoundBox at a base tick.
pub const ADPCM_WORDS: u16 = 0x460b;

pub(super) fn dma<X: Exec>(run: &mut Execution<'_, X>, at: u64, event: top_huc6272::DmaEvent) {
    use top_huc6272::{DmaEffect, DmaInitiator, DmaLane, KramBank, KramPage};
    let master = match event.initiator {
        DmaInitiator::KingScsi => KING,
    };
    let resource = match (event.effect, event.lane) {
        (DmaEffect::ScsiAck, DmaLane::Low) => SCSI_DMA_ACK_LOW,
        (DmaEffect::ScsiAck, DmaLane::High) => SCSI_DMA_ACK_HIGH,
        _ => SCSI_DMA_KRAM,
    };
    let addr = event.address.offset()
        | (u32::from(event.address.bank() == KramBank::B) << 17)
        | (u32::from(event.address.page() == KramPage::One) << 18);
    run.pcfx_application(
        resource,
        &Apply {
            source: SourceId::Master(master),
            class: Class::Change,
            at: Time::pcfx(at),
            order: 5,
            addr,
            written: u32::from(event.data),
            sampled: 0,
            status: CycleStatus::Ok,
        },
    );
}

#[must_use]
pub(super) const fn resource(beat: Beat) -> u16 {
    if matches!(beat.space, Space::Io) {
        IO
    } else {
        MEMORY
    }
}

const fn kind(beat: Beat) -> CycleKind {
    match (beat.space, beat.write.is_some()) {
        (Space::Fetch, _) => CycleKind::Fetch,
        (Space::Io, false) => CycleKind::IoRead,
        (Space::Io, true) => CycleKind::IoWrite,
        (_, false) => CycleKind::Read,
        (_, true) => CycleKind::Write,
    }
}

fn probe_context<X: Exec>(
    run: &mut Execution<'_, X>,
    machine: &PcfxMachine,
    event: &ProbeEvent,
    at: u64,
    beat: Option<Beat>,
    value: Option<u32>,
) {
    if !X::OBSERVED {
        return;
    }
    if let Some(obs) = run
        .exec
        .observer()
        .filter(|obs| obs.wants_pcfx_probe_context())
    {
        let cpu = &machine.cpu;
        obs.pcfx_probe_context(
            event,
            PcfxProbeContext {
                pc: beat.map_or_else(|| cpu.pc(), |beat| beat.instruction_pc),
                registers: cpu.registers(),
                system_register: &|id| cpu.system_register(id),
                peek: &|io, addr| {
                    let space = if io { Space::Io } else { Space::Memory };
                    machine.bus.debug_byte(space, addr, at)
                },
                size: beat.map(|beat| size(beat.width)),
                value,
            },
        );
    }
    run.probe(event);
}

const fn size(width: Width) -> Size {
    match width {
        Width::Byte => Size::Byte,
        Width::Half => Size::Word,
        Width::Word => Size::Long,
    }
}

pub(super) fn issue<X: Exec>(
    run: &mut Execution<'_, X>,
    machine: &PcfxMachine,
    beat: Beat,
    at: u64,
) {
    if !X::OBSERVED {
        return;
    }
    probe_context(
        run,
        machine,
        &ProbeEvent::Before {
            master: CPU,
            addr: beat.address,
            kind: kind(beat),
            at,
        },
        at,
        Some(beat),
        beat.write,
    );
}

pub(super) fn storage_write<X: Exec>(
    run: &mut Execution<'_, X>,
    machine: &PcfxMachine,
    beat: Beat,
    pc: Option<u32>,
    at: u64,
) {
    if !X::OBSERVED {
        return;
    }
    if let Some(obs) = run
        .exec
        .observer()
        .filter(|obs| obs.wants_pcfx_storage_writes())
        && let Some(value) = beat.write
        && let Some((storage, offset, width)) =
            machine
                .bus
                .debug_backing(beat.space, beat.address, beat.width, true)
    {
        obs.pcfx_storage_write(PcfxStorageWrite {
            storage,
            offset,
            size: size(width),
            value: match width {
                Width::Byte => value & 0xff,
                Width::Half => value & 0xffff,
                Width::Word => value,
            },
            pc,
            at: Time::pcfx(at),
        });
    }
}

pub(super) fn granted<X: Exec>(run: &mut Execution<'_, X>, receipt: Receipt) {
    if !X::OBSERVED {
        return;
    }
    let grant = receipt.grant();
    run.reserve(
        resource(grant.beat),
        &Reservation {
            master: CPU,
            seq: {
                let [a, b, c, d, ..] = grant.beat.sequence.to_le_bytes();
                u32::from_le_bytes([a, b, c, d])
            },
            grant: Time::pcfx(receipt.grant),
            end: Some(Time::pcfx(receipt.effect)),
        },
    );
}

pub(super) fn applied<X: Exec>(
    run: &mut Execution<'_, X>,
    machine: &PcfxMachine,
    receipt: Receipt,
    open: bool,
) {
    if !X::OBSERVED {
        return;
    }
    let beat = receipt.grant().beat;
    let status = if open {
        CycleStatus::OpenBus
    } else {
        CycleStatus::Ok
    };
    if let Some(obs) = run
        .exec
        .observer()
        .filter(|obs| obs.wants_pcfx_bus_detail())
    {
        let region =
            machine
                .bus
                .debug_region(beat.space, beat.address, beat.width, beat.write.is_some());
        let read = if !open
            && beat.space == Space::Memory
            && beat.write.is_none()
            && obs.wants_pcfx_backing()
        {
            machine
                .bus
                .debug_read_backing(region, beat.address, beat.width)
                .map(|(offset, width)| (offset, size(width)))
        } else {
            None
        };
        obs.pcfx_bus_detail(region, read, Time::pcfx(receipt.effect));
    }
    let written = beat.write.unwrap_or_default();
    let sampled = receipt.result.unwrap_or_default();
    run.apply(
        resource(beat),
        &Apply {
            source: SourceId::Master(CPU),
            class: if beat.write.is_some() {
                Class::Change
            } else {
                Class::Sample
            },
            at: Time::pcfx(receipt.effect),
            order: 8,
            addr: beat.address,
            written,
            sampled,
            status,
        },
    );
    if !open && beat.write.is_some() {
        storage_write(
            run,
            machine,
            beat,
            Some(beat.instruction_pc),
            receipt.effect,
        );
    }
    let value = beat.write.unwrap_or(sampled);
    probe_context(
        run,
        machine,
        &ProbeEvent::AfterWithStatus {
            master: CPU,
            addr: beat.address,
            size: size(beat.width),
            pc: Some(beat.instruction_pc),
            data: value,
            kind: kind(beat),
            status,
            at: receipt.effect,
        },
        receipt.effect,
        Some(beat),
        Some(value),
    );
}

pub(super) fn instruction<X: Exec>(
    run: &mut Execution<'_, X>,
    machine: &PcfxMachine,
    pc: u32,
    at: u64,
    handler: Option<u32>,
) {
    if !X::OBSERVED {
        return;
    }
    if handler == Some(pc) {
        run.probe(&ProbeEvent::HandlerEntry {
            master: CPU,
            pc,
            at,
        });
    }
    probe_context(
        run,
        machine,
        &ProbeEvent::Insn {
            master: CPU,
            pc,
            at,
        },
        at,
        None,
        None,
    );
}

pub(super) fn cache_eviction<X: Exec>(run: &mut Execution<'_, X>, cpu: &top_v810::Cpu) {
    if !X::OBSERVED {
        return;
    }
    if let Some(obs) = run
        .exec
        .observer()
        .filter(|obs| obs.wants_pcfx_cache_evictions())
    {
        let evicted = cpu.pending_icache_eviction();
        if evicted != 0 {
            obs.pcfx_cache_eviction(evicted);
        }
    }
}

pub(super) fn retired<X: Exec>(
    run: &mut Execution<'_, X>,
    retirement: Retirement,
    machine: &PcfxMachine,
    at: u64,
) {
    if !X::OBSERVED {
        return;
    }
    if let Some(obs) = run.exec.observer() {
        let mut backing = [None; 4];
        if obs.wants_pcfx_backing() {
            let count = if retirement.extension.is_some() { 2 } else { 1 };
            for (half, lanes) in backing.chunks_exact_mut(2).take(count).enumerate() {
                let address = retirement.pc.wrapping_add(if half == 0 { 0 } else { 2 });
                let bus = &machine.bus;
                let region = bus.debug_region(Space::Fetch, address, Width::Half, false);
                if let Some((offset, width)) = bus.debug_read_backing(region, address, Width::Half)
                {
                    lanes[0] = Some((region, offset));
                    if width == Width::Half {
                        lanes[1] = Some((region, offset + 1));
                    }
                }
            }
        }
        obs.pcfx_retired(PcfxRetirement {
            pc: retirement.pc,
            next_pc: retirement.next_pc,
            first: retirement.first,
            extension: retirement.extension,
            sp: machine.cpu.registers()[3],
            at: Time::pcfx(at),
            backing,
        });
    }
    // The next instruction starts on this edge. Its stops land after the edge,
    // where this instruction's results are visible.
    run.last_commit[usize::from(CPU)] = at;
    run.probe_committed(&ProbeEvent::InsnEnd { master: CPU, at }, Some(at));
}

pub(super) fn exception<X: Exec>(run: &mut Execution<'_, X>, exception: Exception, at: u64) {
    if !X::OBSERVED {
        return;
    }
    run.last_commit[usize::from(CPU)] = at;
    run.pcfx_application(
        CPU_EXCEPTION,
        &Apply {
            source: SourceId::Master(CPU),
            class: Class::Start,
            at: Time::pcfx(at),
            order: 8,
            addr: exception.return_pc,
            written: u32::from(exception.code),
            sampled: exception.handler.unwrap_or_default(),
            status: CycleStatus::Ok,
        },
    );
    let kind = match exception.kind {
        ExceptionKind::Interrupt | ExceptionKind::Nmi => InputKind::Interrupt,
        ExceptionKind::Reset => InputKind::Reset,
        _ => return,
    };
    run.probe(&ProbeEvent::Accept {
        master: CPU,
        kind,
        at,
    });
}

pub(super) fn progress<X: Exec>(run: &mut Execution<'_, X>, at: u64) {
    if !X::OBSERVED {
        return;
    }
    run.apply(
        STRING_PROGRESS,
        &Apply {
            source: SourceId::Master(CPU),
            class: Class::Change,
            at: Time::pcfx(at),
            order: 8,
            addr: 0,
            written: 0,
            sampled: 0,
            status: CycleStatus::Ok,
        },
    );
}

pub(super) fn irq_lines<X: Exec>(
    run: &mut Execution<'_, X>,
    at: u64,
    order: u8,
    lines: u8,
    level: Option<u8>,
) {
    run.pcfx_application(
        IRQ_LINES,
        &Apply {
            source: SourceId::Master(CPU),
            class: Class::Change,
            at: Time::pcfx(at),
            order,
            addr: 0,
            written: level.map_or(0, |level| u32::from(level) + 1),
            sampled: u32::from(lines),
            status: CycleStatus::Ok,
        },
    );
}

pub(super) fn signal<X: Exec>(
    run: &mut Execution<'_, X>,
    at: u64,
    device: u8,
    resource: u16,
    order: u8,
    sampled: u32,
) {
    run.pcfx_application(
        resource,
        &Apply {
            source: SourceId::Master(device),
            class: Class::Change,
            at: Time::pcfx(at),
            order,
            addr: 0,
            written: 0,
            sampled,
            status: CycleStatus::Ok,
        },
    );
}

/// Register targets accepted by a debugger transaction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxRegisterEdit {
    Pc(u32),
    General(u8, u32),
    System(u8, u32),
}

/// Independent VDC wired to the console's video encoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxVdc {
    A,
    B,
}

/// Physical memory spaces within either VDC, addressed in words.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxVdcSpace {
    Vram,
    Satb,
}

impl System<Pcfx> {
    /// Inspect a VDC's beam, registers, data latch and IRQ without strobes.
    #[must_use]
    pub fn pcfx_vdc(&self, vdc: PcfxVdc) -> &top_huc6270::Vdc {
        &self.machine.sys.bus.vdc[vdc as usize]
    }

    /// Peek a physical word. Returns None beyond the selected memory's end.
    #[must_use]
    pub fn pcfx_peek_vdc(&self, vdc: PcfxVdc, space: PcfxVdcSpace, word: usize) -> Option<u16> {
        use top_huc6270::Vdc;
        let key = match space {
            PcfxVdcSpace::Vram => Vdc::VRAM_BLOCK,
            PcfxVdcSpace::Satb => Vdc::SATB_BLOCK,
        };
        self.pcfx_vdc(vdc).peek_word(key, word)
    }

    /// Inspect encoder state and its live and latched mixer controls.
    #[must_use]
    pub fn pcfx_encoder(&self) -> super::huc6261::Huc6261View {
        self.machine.sys.bus.encoder.debug_view()
    }

    /// Inspect a palette word without changing the address or read latch.
    #[must_use]
    pub fn pcfx_peek_palette(&self, index: u16) -> Option<u16> {
        (usize::from(index) < super::huc6261::PALETTE_ENTRIES)
            .then(|| self.machine.sys.bus.encoder.peek_palette(index))
    }

    /// Side-effect-free KING layer, affine and KRAM inspection.
    #[must_use]
    pub fn pcfx_king(&self) -> top_huc6272::KingDebugView<'_> {
        self.machine.sys.bus.king.debug_view()
    }

    /// Peek a KRAM word using the current KING geometry.
    #[must_use]
    pub fn pcfx_peek_kram(&self, address: top_huc6272::KramAddress) -> u16 {
        self.machine.sys.bus.king.peek_kram(address)
    }

    /// Side-effect-free Rainbow decoder inspection.
    #[must_use]
    pub fn pcfx_rainbow(&self) -> top_huc6271::DecoderView {
        self.machine.sys.bus.rainbow.0.decoder_view()
    }

    /// Number of decoded rows available through the Rainbow frame peek.
    #[must_use]
    pub fn pcfx_rainbow_height(&self) -> usize {
        self.machine.sys.bus.rainbow.0.decoded_height()
    }

    /// Peek one decoded Rainbow row from the retained strip capture.
    #[must_use]
    pub fn pcfx_peek_rainbow_line(&self, row: usize) -> Option<top_huc6271::Line> {
        self.machine.sys.bus.rainbow.0.peek_decoded_line(row)
    }

    /// Inspect held audio and decoder state without requesting a KING word.
    #[must_use]
    pub fn pcfx_soundbox(&self) -> super::soundbox::View {
        self.machine.sys.bus.sound.view()
    }

    /// The SoundBox PSG, for voice registers, waveforms and per-voice levels.
    #[must_use]
    pub fn pcfx_psg(&self) -> &top_hucpsg::Psg {
        &self.machine.sys.bus.psg
    }

    /// The presented audio sources.
    #[must_use]
    pub fn pcfx_audio_mix(&self) -> super::soundbox::AudioMix {
        self.machine
            .sys
            .monitor
            .map_or(super::soundbox::AudioMix::ALL, |(mix, _)| mix)
    }

    /// Mute or solo sources from the current cut on. Presentation only: chip
    /// state and saved states do not change.
    pub fn set_pcfx_audio_mix(&mut self, mix: super::soundbox::AudioMix) {
        self.machine.sys.set_audio_mix(mix);
    }

    /// Inspect KING's SCSI initiator and the target without reading through either bus.
    #[must_use]
    pub fn pcfx_cd_debug(&self) -> (super::DriveView, u16, [(u8, u32); 12]) {
        let bus = &self.machine.sys.bus;
        (
            bus.drive.debug_view(),
            bus.king.peek_port(2),
            [1, 2, 3, 5, 6, 8, 9, 10, 11, 12, 13, 15]
                .map(|index| (index, bus.king.register_latch(index))),
        )
    }

    /// The mounted disc's immutable table of contents.
    #[must_use]
    pub fn pcfx_cd_toc(&self) -> Option<&crate::CdToc> {
        let drive = &self.machine.sys.bus.drive;
        drive
            .mounted
            .and_then(|index| drive.discs.get(usize::from(index)))
    }

    /// The mounted disc index and the drive's immutable staging bytes.
    #[must_use]
    pub fn pcfx_drive(&self) -> (Option<u8>, &[u8]) {
        let drive = &self.machine.sys.bus.drive;
        (drive.mounted, drive.buffer())
    }

    /// Read the `V810` bus without acknowledging or advancing any device.
    #[must_use]
    pub fn pcfx_peek(&self, space: Space, address: u32, width: Width) -> u32 {
        self.machine
            .sys
            .bus
            .peek(space, address, width, self.cut().edge)
    }

    #[must_use]
    pub fn pcfx_dram(&self) -> &[u8] {
        self.machine.sys.bus.dram.bytes()
    }

    #[must_use]
    pub fn pcfx_bios(&self) -> &[u8] {
        &self.machine.sys.bus.bios
    }

    #[must_use]
    pub fn pcfx_v810(&self) -> &top_v810::Cpu {
        &self.machine.sys.cpu
    }

    /// One mapped byte from the selected bus, with no side effects.
    #[must_use]
    pub fn pcfx_debug_byte(&self, space: Space, address: u32) -> Option<u8> {
        self.machine
            .sys
            .bus
            .debug_byte(space, address, self.cut().edge)
    }

    /// Physical byte offset behind a CPU memory address.
    #[must_use]
    pub fn pcfx_storage_at(&self, address: u32) -> Option<(PcfxStorage, u32)> {
        self.machine
            .sys
            .bus
            .debug_backing(Space::Memory, address, Width::Byte, false)
            .map(|(storage, offset, _)| (storage, offset))
    }

    /// Edit physical storage at the current cut. Ranges in each storage must
    /// be in ascending order and disjoint. The batch validates before any
    /// cells change. Bus and port effects use timed host ingress separately.
    pub fn pcfx_edit_storage(&mut self, writes: &[(PcfxStorage, usize, &[u8])]) -> bool {
        if self.machine.canonical().is_err() {
            return false;
        }
        let bus = &mut self.machine.sys.bus;
        let cpu = &mut self.machine.sys.cpu;
        // Resolve fetch lanes, including the byte-wide backup memories.
        // Only changed cells may override bytes already in the I-cache.
        let window = [0, 1, 2, 3].map(|i| {
            let address = cpu.pc().wrapping_add(i);
            let (storage, offset, width) =
                bus.debug_backing(Space::Fetch, address & !1, Width::Half, false)?;
            let lane = address & 1;
            (lane < width.bytes()).then_some((storage, (offset + lane) as usize))
        });
        let mut edits = [None; 4];
        let mut ends = [0; 3];
        let mut changed = [false; 3];
        for &(storage, start, bytes) in writes {
            let (index, cells, generation) = match storage {
                PcfxStorage::Dram => (0, &bus.dram, 0),
                PcfxStorage::InternalBackup => (1, &bus.internal.cells, bus.internal.generation),
                PcfxStorage::FxBmp => {
                    let Some(card) = &bus.card else { return false };
                    (2, &card.cells, card.generation)
                }
            };
            let Some(end) = start.checked_add(bytes.len()) else {
                return false;
            };
            let Some(old) = cells.bytes().get(start..end) else {
                return false;
            };
            if start < ends[index] || (old != bytes && generation == u64::MAX) {
                return false;
            }
            ends[index] = end;
            changed[index] |= old != bytes;
            for (edit, target) in edits.iter_mut().zip(window) {
                if let Some((block, offset)) = target
                    && storage == block
                    && (start..end).contains(&offset)
                    && old[offset - start] != bytes[offset - start]
                {
                    *edit = Some(bytes[offset - start]);
                }
            }
        }
        if edits.iter().any(Option::is_some) && !cpu.debug_edit_instruction(bus, edits) {
            return false;
        }
        for &(storage, start, bytes) in writes {
            let cells = match storage {
                PcfxStorage::Dram => &mut bus.dram,
                PcfxStorage::InternalBackup => &mut bus.internal.cells,
                PcfxStorage::FxBmp => {
                    let Some(card) = &mut bus.card else {
                        unreachable!()
                    };
                    &mut card.cells
                }
            };
            if cells.bytes()[start..start + bytes.len()] != *bytes {
                let written = cells.write(start, bytes);
                debug_assert!(written);
            }
        }
        if changed[1] {
            bus.internal.generation += 1;
        }
        if changed[2]
            && let Some(card) = &mut bus.card
        {
            card.generation += 1;
        }
        if changed.into_iter().any(|value| value) {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        true
    }

    /// Apply a batch before the current instruction executes. A refused batch
    /// leaves all registers unchanged. Valid writes keep the effective bit
    /// masks. A PC edit abandons a fetch that is still on the bus.
    pub fn pcfx_edit_registers(&mut self, edits: &[PcfxRegisterEdit]) -> bool {
        if self.machine.canonical().is_err() {
            return false;
        }
        let mut cpu = self.machine.sys.cpu.clone();
        for edit in edits {
            let accepted = match *edit {
                PcfxRegisterEdit::Pc(value) => cpu.set_pc(value),
                PcfxRegisterEdit::General(id, value) => cpu.set_register(id, value),
                PcfxRegisterEdit::System(id, value) => cpu.set_system_register(id, value),
            };
            if !accepted {
                return false;
            }
        }
        if self.machine.sys.cpu != cpu {
            let edge = self.cut().edge;
            let clock = &mut self.machine.sys.clock;
            if cpu.bus_state().is_none() && clock.receipt.take().is_some() {
                clock.cpu_at = edge.next_multiple_of(Q);
            }
            self.machine.sys.cpu = cpu;
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        true
    }

    /// The CPU receipt and its grant/effect stamps for trace and debugger views.
    #[must_use]
    pub fn pcfx_bus_state(&self) -> Option<(BusState, Time, Time)> {
        let receipt = self.machine.sys.clock.receipt?;
        Some((
            receipt.state(),
            Time::pcfx(receipt.grant),
            Time::pcfx(receipt.effect),
        ))
    }

    /// Borrow the cells and machine-side write generation of a fitted store.
    #[must_use]
    pub fn pcfx_backup(&self, store: PcfxSaveStore) -> Option<(&[u8], u64)> {
        let bus = &self.machine.sys.bus;
        let backup = match store {
            PcfxSaveStore::Internal => &bus.internal,
            PcfxSaveStore::FxBmp => bus.card.as_ref()?,
        };
        Some((backup.cells.bytes(), backup.generation))
    }

    pub fn run_pcfx_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<PcfxMachine>,
        endpoint: &mut Slot<PcfxMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_pcfx_stoppable_with_output(inspect, target, recovery, endpoint, &mut ())
    }

    /// Discover a cut, retain only effects strictly before it, and report the
    /// rules tied there. The sink retains only that canonical A/V prefix.
    pub fn run_pcfx_stoppable_with_output<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<PcfxMachine>,
        endpoint: &mut Slot<PcfxMachine>,
        sink: &mut impl PcfxOutput,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_pcfx_observed(inspect, target, recovery, endpoint, sink, false)
    }

    /// Stoppable field execution follows the same reset-adjusted field bound as Play.
    pub fn run_pcfx_field_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        field: super::PcfxField,
        recovery: &mut Slot<PcfxMachine>,
        endpoint: &mut Slot<PcfxMachine>,
        sink: &mut impl PcfxOutput,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        if Pcfx::reference_bounds(&self.machine.sys, field.start, self.cut()).is_none() {
            return RunOutcome::InvalidTarget;
        }
        self.run_pcfx_observed(inspect, field.target, recovery, endpoint, sink, true)
    }

    /// Internal rollback keeps the exact presentation integrator. A user load
    /// starts it from the saved canonical mixer instead.
    fn pcfx_load_debug_cut(
        &mut self,
        slot: &mut Slot<PcfxMachine>,
        monitor: Option<(super::soundbox::AudioMix, super::soundbox::mixer::Mixer)>,
    ) -> Result<(), top_state::StateError> {
        top_state::load(&mut self.machine, slot)?;
        self.machine.sys.monitor = monitor;
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // Discovery, retained replay and tie probing are one transaction.
    fn run_pcfx_observed<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<PcfxMachine>,
        endpoint: &mut Slot<PcfxMachine>,
        sink: &mut impl PcfxOutput,
        field: bool,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Pcfx::reference_bounds(&self.machine.sys, from, target).is_none() {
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
        if from == target {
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
        let mark = RunMark::take(inspect);
        let output = sink.mark();
        let recovery_monitor = self.machine.sys.monitor;
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, target, &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_exact_matches();
        let fault = self.machine.sys.run_av(&mut run, sink, field).err();
        let cut = Time::pcfx(
            fault
                .as_ref()
                .map_or(run.stop_at, |(time, _)| time.edge.min(run.stop_at)),
        );
        let mut ties = Vec::new();
        take_ties(&mut run.requests, cut.edge, &mut ties);
        if run.through.is_some_and(|at| at >= cut.edge) {
            mark.restore(run.exec);
            sink.rewind(output);
            if let Err(error) = self.pcfx_load_debug_cut(recovery, recovery_monitor) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retain = Execution::new_reference(run.exec, cut, &TABLE);
            retain.pass = Pass::Retain;
            retain.from = from.edge;
            retain.with_exact_matches();
            if let Err((cut, fault)) = self.machine.sys.run_av(&mut retain, sink, false) {
                self.machine.set_cut(cut);
                return fault.outcome(cut);
            }
            take_ties(&mut retain.requests, cut.edge, &mut ties);
        }
        self.machine.set_cut(cut);

        let fault = fault.filter(|(at, _)| *at == cut);
        let inspect = run.exec;
        if fault.is_none() && cut.edge < super::RUN_HORIZON {
            if let Err(error) = self.save(endpoint) {
                mark.restore(inspect);
                sink.rewind(output);
                let error = self
                    .pcfx_load_debug_cut(recovery, recovery_monitor)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            let retained = RunMark::take(inspect);
            let endpoint_monitor = self.machine.sys.monitor;
            self.machine.begin_provisional();
            let mut test = Execution::new_reference(inspect, Time::pcfx(cut.edge + 1), &TABLE);
            test.pass = Pass::Ties;
            test.from = cut.edge;
            test.with_exact_matches();
            let _ = self.machine.sys.run_av(&mut test, &mut (), false);
            take_ties(&mut test.requests, cut.edge, &mut ties);
            retained.restore(test.exec);
            if let Err(error) = self.pcfx_load_debug_cut(endpoint, endpoint_monitor) {
                mark.restore(test.exec);
                sink.rewind(output);
                let error = self
                    .pcfx_load_debug_cut(recovery, recovery_monitor)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
        }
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
        if let Some((_, fault)) = fault {
            fault.outcome(cut)
        } else if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxTraceItem {
    Probe {
        at: Time,
        event: ProbeEvent,
    },
    Grant {
        space: u16,
        grant: Reservation,
    },
    Apply {
        space: u16,
        effect: Apply,
    },
    Gap {
        first: Time,
        last: Time,
        dropped: u64,
    },
}

/// Retains the first `capacity` observations and an explicit gap for later
/// events. The gap is part of the rewind mark, including across replay.
pub struct PcfxTrace {
    entries: Vec<PcfxTraceItem>,
    capacity: usize,
    gap: Option<(Time, Time, u64)>,
}

impl PcfxTrace {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: Vec::new(),
            capacity,
            gap: None,
        }
    }

    pub fn items(&self) -> impl Iterator<Item = PcfxTraceItem> + '_ {
        self.entries
            .iter()
            .copied()
            .chain(self.gap.map(|(first, last, dropped)| PcfxTraceItem::Gap {
                first,
                last,
                dropped,
            }))
    }

    fn record(&mut self, at: Time, item: PcfxTraceItem) {
        if self.entries.len() < self.capacity {
            self.entries.push(item);
        } else {
            let (first, last, dropped) = self.gap.get_or_insert((at, at, 0));
            *first = Time::pcfx(first.edge.min(at.edge));
            *last = Time::pcfx(last.edge.max(at.edge));
            *dropped = dropped.saturating_add(1);
        }
    }
}

impl Observer for PcfxTrace {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &top_bus::Event) {}

    fn reserve(&mut self, space: u16, grant: &Reservation) {
        self.record(
            grant.grant,
            PcfxTraceItem::Grant {
                space,
                grant: *grant,
            },
        );
    }

    fn apply(&mut self, space: u16, effect: &Apply) {
        self.record(
            effect.at,
            PcfxTraceItem::Apply {
                space,
                effect: *effect,
            },
        );
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> top_bus::Flow<Self::Reason> {
        let edge = match *event {
            ProbeEvent::Insn { at, .. }
            | ProbeEvent::HandlerEntry { at, .. }
            | ProbeEvent::InsnEnd { at, .. }
            | ProbeEvent::Before { at, .. }
            | ProbeEvent::After { at, .. }
            | ProbeEvent::Accept { at, .. }
            | ProbeEvent::AfterWithStatus { at, .. } => at,
            ProbeEvent::AddressError { attempted, .. } => attempted.request.edge,
        };
        let at = Time::pcfx(edge);
        self.record(at, PcfxTraceItem::Probe { at, event: *event });
        top_bus::Flow::Continue
    }
}

impl Rewind for PcfxTrace {
    type Mark = (usize, Option<(Time, Time, u64)>);

    fn mark(&mut self) -> Self::Mark {
        (self.entries.len(), self.gap)
    }

    fn rewind(&mut self, &(len, gap): &Self::Mark) {
        self.entries.truncate(len);
        self.gap = gap;
    }
}

trait PcfxObserve {
    /// Deliver an application, then stop after its edge if a PC-FX rule matches it.
    fn pcfx_application(&mut self, resource: u16, event: &Apply);
}

impl<X: Exec> PcfxObserve for Execution<'_, X> {
    fn pcfx_application(&mut self, resource: u16, event: &Apply) {
        self.apply(resource, event);
        if !self.matching() {
            return;
        }
        let Some(Flow::Stop(reason)) =
            self.observe(|obs| Observer::pcfx_application(obs, resource, event))
        else {
            return;
        };
        self.submit_hit(Hit {
            site: StopSite::Application {
                resource,
                event: *event,
            },
            source: event.source,
            at: event.at,
            cut: self.time(event.at.edge + 1),
            occurrence: 0,
            reason,
            pending: false,
        });
    }
}
