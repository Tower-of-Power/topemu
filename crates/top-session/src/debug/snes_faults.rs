// SPDX-License-Identifier: MPL-2.0
//! SNES guest-fault diagnostics, batch 1 (#967, epic #651).
//!
//! Used in the native SNES debugger on all named board rows. The collector
//! consumes physical effects through the shared observer and never stops a run.
//!
//! | Ports or storage | Observation |
//! |---|---|
//! | $2118/19, $2139/3A | VRAM data and buffered reads |
//! | $2122/$213B, $2104/$2138 | CGRAM and OAM writes and reads |
//! | $2180–83, $420B/C | Indirect WRAM and DMA/HDMA |
//! | $4016/17, $4212.0 | Manual and automatic joypad polling |
//! | $4203/06, $4214–17 | Arithmetic start and results |
//! | $21xx, $420B/C, $43xx on the A bus | DMA and HDMA addresses |
//! | ARAM, $F0/$F1, S-DSP echo | S-SMP fetches/data, write gate, DSP stores |
//!
//! 1. VRAM writes before `VBlank` with force blank off are blocked, including `HBlank`
//!    and V=0. The VMAIN-selected lane still steps VMADD (consensus [1]).
//! 2. On visible lines at master clocks 88 through 1095, a CGRAM high write
//!    commits both bytes at the palette bus index. The CPU phase and index
//!    still advance (consensus [1]). OAM before `VBlank` with force blank off
//!    redirects writes to the packed high-table byte for the active OBJ entry,
//!    and advances the CPU pointer (single-source, Mesen2 baseline [1]). The
//!    notice names the destination selected by the actual PPU state.
//! 3. WRAM to WMDATA suppresses the B-bus write. WMDATA to WRAM suppresses
//!    the B-bus read and writes invalid data ($FF in this model) to the A-bus
//!    destination. Neither direction increments WMADD (consensus for the
//!    conflict, single-source for $FF [2]).
//! 4. The Rev 1 collision and S-CPU-A INIDISP latch are provisional witnesses
//!    [2,3]. `ntsc-shvc-111` can halt if the last MDMA byte coincides with an
//!    HDMA request. On `ntsc-shvc-211` and `ntsc-3chip-212`, an HDMA write to
//!    INIDISP with BBAD=$00 can make the next nonzero MDMAEN transfer zero
//!    bytes and leave DAS unchanged. S-CPU-B and S-CPUN A rows do neither.
//! 5. A manual read while HVBJOY.0 is set clocks the controller serial path
//!    used by that port's auto-reader (hw-measured and consensus [2]).
//! 6. WRAM/ARAM/VRAM/CGRAM/OAM start with no software-defined bytes. Writes mark
//!    only their physical destinations. The register checks cover the undefined
//!    cold WMADD and arithmetic product/remainder [2,3,4]. Reads are evidence
//!    of possible reliance, including DMA inputs and buffered VRAM data. A
//!    late start, state replacement or debugger edit ends cold-start tracking
//!    because the preceding writes are unknown. Warm reset preserves the map.
//! 7. An S-DSP ARAM store at echo T29/T30 overlapping bytes previously fetched
//!    as SPC700 code is a *possible* fault. EDL=0 still writes if enabled by
//!    FLG.5. IPL overlay fetches are excluded. Both bytes of each enabled
//!    channel's store are observed, including same-value writes [4,5].
//! 8. A multiply takes 8 CPU cycles and a divide 16. A result read before the end
//!    returns the partial value (consensus [6]). A write to WRMPYB or WRDIVB in
//!    that time changes RDMPY and starts nothing (consensus, and single-source
//!    for the last cycle, U-1508 [6]).
//! 9. The DMA drives no A-bus access to the B-bus range or its own registers. A
//!    blocked read supplies the last bus value and a blocked write is lost. The
//!    model blocks $2100–$21FF, $420B, $420C and $4300–$437F in system banks,
//!    which every reference blocks. One reference also blocks $4000–$421F, and
//!    this rule stays quiet there (U-1506 [2]).
//!
//! Existing unknowns U-1505/U-1506/U-1510 and U-1522–U-1524 cover the silicon
//! boundaries. U-1552/U-1556 cover S-SMP TEST and cold APU state. The rules
//! report observed model outcomes at these boundaries.
//!
//! [1] `crates/top-sppu/src/lib.rs:232` (PPU memory arbitration).
//! [2] `crates/top-snes/src/board.rs:128`, `:298`, `:418`, `:628`.
//! [3] `crates/top-snes/src/sys.rs:47`, `:559`, `:802`.
//! [4] `crates/top-spc700/src/lib.rs:94`, `:330`, `:725`.
//! [5] `crates/top-sdsp/src/lib.rs:503`, `:650`.
//! [6] `crates/top-snes/src/board.rs`, section 4 (multiply and divide units).
//!
//! Stage 2 author: gpt-6.2-sol. Based on these merged in-repo specifications.

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::{
    Scratch, Slot, StateError, Time,
    snes::{
        BusBeat, CpuCycleKind, FaultCell, FaultEvent, FaultProbe, Machine, Memory, SnesDebugExt,
        SnesExt, SnesStateExt, SpcCycle, SpcCycleRole, witness::BusSource,
    },
};
use top_host_api::{
    DebugError, GuestFaultsView, SnesProbeExt,
    guest::{
        GuestAccess, GuestCause, GuestCpu, GuestDetail, GuestDiagnostic,
        GuestDiagnosticKind as Kind, GuestLatch, SnesFaultSource,
    },
};

use super::snes::SnesDebugSession;

pub(super) struct Faults {
    pub(super) probe: FaultProbe,
    pub(super) collector: Collector,
}

impl SnesDebugSession {
    /// Enable or disable passive SNES guest diagnostics. Cold-start tracking
    /// requires this to be enabled before the machine executes.
    pub fn set_guest_diagnostics(&mut self, enabled: bool) {
        if enabled && self.faults.is_none() {
            let epoch = self.system.snes_debug_epoch();
            let cold = epoch == self.boot_epoch && self.system.cut() == Time::snes_master(0);
            self.faults = Some(Box::new(Faults {
                probe: FaultProbe::default(),
                collector: Collector::new(cold, epoch),
            }));
        } else if !enabled {
            self.faults = None;
        }
    }

    /// Take diagnostics for the shared guest notice and Copy prompt.
    #[must_use]
    pub fn take_guest_diagnostics(&mut self) -> Vec<GuestDiagnostic> {
        self.sync_guest_diagnostics();
        self.faults.as_mut().map_or_else(Vec::new, |faults| {
            core::mem::take(&mut faults.collector.pending)
        })
    }

    /// Save a slot that can be used as a rewind checkpoint.
    ///
    /// # Errors
    /// Propagates an incompatible slot or snapshot codec error.
    pub fn save_snes_slot(&mut self, slot: &mut Slot<Machine>) -> Result<(), StateError> {
        self.system.save(slot)
    }

    /// Restore a saved slot, including a rewind checkpoint.
    ///
    /// # Errors
    /// Refuses a slot from an incompatible machine or an unavailable state.
    pub fn restore_snes_slot(&mut self, slot: &mut Slot<Machine>) -> Result<(), StateError> {
        self.system.load(slot)?;
        self.resume = None;
        self.audio_tools.clear_capture();
        if let Some(events) = &mut self.events {
            events.clear();
        }
        self.sync_guest_diagnostics();
        Ok(())
    }

    /// Load a positional SNES snapshot.
    ///
    /// # Errors
    /// Refuses incompatible or invalid continuation bytes.
    pub fn load_snes_positional(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        self.system.load_snes_positional(input, scratch)?;
        self.resume = None;
        self.audio_tools.clear_capture();
        if let Some(events) = &mut self.events {
            events.clear();
        }
        self.sync_guest_diagnostics();
        Ok(())
    }

    /// Schedule a warm reset. Its effect releases the guest-fault latches.
    #[must_use]
    pub fn snes_reset_at(&mut self, at: Time) -> bool {
        self.sync_guest_diagnostics();
        if !self.system.snes_reset_at(at) {
            return false;
        }
        self.resume = None;
        if let Some(faults) = &mut self.faults {
            faults.collector.epoch = self.system.snes_debug_epoch();
        }
        true
    }

    pub(super) fn sync_guest_diagnostics(&mut self) {
        if let Some(faults) = &mut self.faults {
            let epoch = self.system.snes_debug_epoch();
            if faults.collector.epoch != epoch {
                faults.collector.discard();
                faults.collector.initialised = None;
                faults.collector.epoch = epoch;
            }
        }
    }

    /// The machine moved without the observer, so the record of written memory has holes and the
    /// last instruction seen is not the cause of what comes next.
    pub(super) fn lose_initialisation(&mut self) {
        if let Some(faults) = &mut self.faults {
            faults.collector.initialised = None;
            faults.collector.cpu_pc = None;
        }
    }
}

impl SnesProbeExt for SnesDebugSession {
    fn snes_faults_tracking(&self) -> bool {
        self.faults.is_some()
    }

    fn set_snes_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.set_guest_diagnostics(enabled);
        Ok(())
    }

    fn snes_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        let collector = &self
            .faults
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .collector;
        Ok(GuestFaultsView {
            found: collector.found.clone(),
            ram_armed: collector.initialised.is_some(),
        })
    }

    fn clear_snes_faults(&mut self) -> Result<(), DebugError> {
        let collector = &mut self
            .faults
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .collector;
        collector.forget();
        Ok(())
    }
}

struct Initialised {
    wram: Vec<bool>,
    aram: Vec<bool>,
    vram: Vec<bool>,
    cgram: Vec<bool>,
    oam: Vec<bool>,
    wmadd: u8,
    math_product: bool,
    vram_buffer: Option<(u16, [bool; 2])>,
}

impl Initialised {
    fn new() -> Self {
        Self {
            wram: vec![false; 0x2_0000],
            aram: vec![false; 0x1_0000],
            vram: vec![false; 0x1_0000],
            cgram: vec![false; 512],
            oam: vec![false; 544],
            wmadd: 0,
            math_product: false,
            vram_buffer: None,
        }
    }

    fn cells(&mut self, memory: Memory) -> &mut [bool] {
        match memory {
            Memory::Wram => &mut self.wram,
            Memory::Aram => &mut self.aram,
            Memory::Vram => &mut self.vram,
            Memory::Cgram => &mut self.cgram,
            Memory::Oam => &mut self.oam,
            Memory::Rom | Memory::Sram => &mut [],
        }
    }

    fn access(&mut self, beat: BusBeat, storage: Option<FaultCell>) -> Option<(&'static str, u32)> {
        let reg = io(beat.address);
        match (beat.write, reg) {
            (true, Some(0x2181..=0x2183)) => {
                self.wmadd |= 1 << (beat.address & 3);
            }
            (_, Some(0x2180)) if self.wmadd != 0b1110 => {
                return Some(("WMADD", 0x2180));
            }
            (true, Some(0x4203 | 0x4206)) => self.math_product = true,
            (false, Some(0x4216 | 0x4217)) if !self.math_product => {
                return Some(("arithmetic result register", beat.address));
            }
            _ => {}
        }
        let cell = storage?;
        let start = usize::try_from(cell.byte).ok()?;
        let bytes = self
            .cells(cell.memory)
            .get_mut(start..start + usize::from(cell.width))?;
        if beat.write {
            bytes.fill(true);
            None
        } else if bytes.contains(&false) {
            let name = match cell.memory {
                Memory::Wram => "WRAM",
                Memory::Aram => "ARAM",
                Memory::Vram => "VRAM",
                Memory::Cgram => "CGRAM",
                Memory::Oam => "OAM",
                Memory::Rom | Memory::Sram => return None,
            };
            Some((name, cell.byte))
        } else {
            None
        }
    }
}

pub(super) struct Collector {
    latch: GuestLatch,
    /// Findings the host has not taken yet.
    pending: Vec<GuestDiagnostic>,
    /// Every finding since the latch was last released, one per rule.
    found: Vec<GuestDiagnostic>,
    epoch: u64,
    initialised: Option<Initialised>,
    fetched: Vec<bool>,
    cpu_pc: Option<u32>,
}

impl Collector {
    fn new(cold: bool, epoch: u64) -> Self {
        Self {
            latch: GuestLatch::default(),
            pending: Vec::new(),
            found: Vec::new(),
            epoch,
            initialised: cold.then(Initialised::new),
            fetched: vec![false; 0x1_0000],
            cpu_pc: None,
        }
    }

    fn forget(&mut self) {
        self.latch = GuestLatch::default();
        self.pending.clear();
        self.found.clear();
    }

    fn discard(&mut self) {
        self.forget();
        self.fetched.fill(false);
        self.cpu_pc = None;
    }

    pub(super) fn reset(&mut self) {
        self.discard();
        if let Some(initialised) = &mut self.initialised {
            initialised.vram_buffer = None;
        }
    }

    pub(super) fn cpu_fetch(&mut self, pc: u32) {
        self.cpu_pc = Some(pc);
    }

    fn emit(&mut self, diagnostic: GuestDiagnostic) {
        if self.latch.fire(diagnostic.kind) {
            self.pending.push(diagnostic);
            self.found.push(diagnostic);
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(super) fn board(&mut self, event: FaultEvent) {
        match event {
            FaultEvent::Access { beat, storage } => {
                if consumes(beat)
                    && let Some((memory, byte)) = self
                        .initialised
                        .as_mut()
                        .and_then(|i| i.access(beat, storage))
                {
                    self.bus_diagnostic(
                        Kind::SnesUninitialised,
                        beat,
                        byte,
                        GuestDetail::SnesStorage {
                            memory,
                            source: source(beat.source),
                        },
                    );
                }
            }
            FaultEvent::VramBlocked { beat, byte } => {
                self.ppu(Kind::SnesVramBlocked, beat, byte, None);
            }
            FaultEvent::VramRefill(word) => {
                if let Some(initialised) = &mut self.initialised {
                    initialised.vram_buffer = word.map(|word| {
                        let byte = usize::from(word) * 2;
                        (word, [initialised.vram[byte], initialised.vram[byte + 1]])
                    });
                }
            }
            FaultEvent::VramRead { beat, high } => {
                if consumes(beat)
                    && let Some((word, lanes)) =
                        self.initialised.as_ref().and_then(|i| i.vram_buffer)
                    && !lanes[usize::from(high)]
                {
                    self.bus_diagnostic(
                        Kind::SnesUninitialised,
                        beat,
                        u32::from(word) * 2 + u32::from(high),
                        GuestDetail::SnesStorage {
                            memory: "VRAM read buffer",
                            source: source(beat.source),
                        },
                    );
                }
            }
            FaultEvent::Redirect {
                beat,
                requested,
                actual,
            } => {
                let kind = if actual.memory == Memory::Cgram {
                    Kind::SnesCgramRedirect
                } else {
                    Kind::SnesOamRedirect
                };
                self.ppu(kind, beat, requested, Some(actual.byte));
            }
            FaultEvent::WramConflict {
                at,
                source: engine,
                a,
                reverse,
            } => {
                self.dma_address(Kind::SnesWramDmaConflict, at, engine, a, reverse);
            }
            FaultEvent::DmaHalt {
                at,
                board,
                source: engine,
            } => {
                self.emit(GuestDiagnostic {
                    kind: Kind::SnesDmaRevision,
                    cpu: GuestCpu::W65C816,
                    access: GuestAccess::Write,
                    address: 0x420c,
                    at: at.edge,
                    cause: None,
                    detail: GuestDetail::SnesDma {
                        source: source(engine),
                        reverse: false,
                        board: Some(board.name()),
                    },
                });
            }
            FaultEvent::DmaRejected { beat, board } => {
                self.bus_diagnostic(
                    Kind::SnesDmaRevision,
                    beat,
                    0x420b,
                    GuestDetail::SnesDma {
                        source: source(beat.source),
                        reverse: false,
                        board: Some(board.name()),
                    },
                );
            }
            FaultEvent::ManualJoyRead(beat) => {
                self.bus_diagnostic(
                    Kind::SnesManualJoyRead,
                    beat,
                    beat.address & 0xffff,
                    GuestDetail::None,
                );
            }
            FaultEvent::MathBusy {
                beat,
                dividing,
                remaining,
            } => {
                if consumes(beat) {
                    self.bus_diagnostic(
                        Kind::SnesMathBusy,
                        beat,
                        beat.address & 0xffff,
                        GuestDetail::SnesMath {
                            dividing,
                            remaining,
                        },
                    );
                }
            }
            FaultEvent::DmaForbidden {
                at,
                source: engine,
                a,
                reverse,
            } => {
                self.dma_address(Kind::SnesDmaForbidden, at, engine, a, reverse);
            }
            FaultEvent::EchoWrite { at, address } => self.echo(at, address),
        }
    }

    /// A DMA byte that lost one of its two sides. A conflict loses the B-bus side and a
    /// forbidden address loses the A-bus side.
    fn dma_address(&mut self, kind: Kind, at: Time, engine: BusSource, a: u32, reverse: bool) {
        let read = match kind {
            Kind::SnesDmaForbidden => !reverse,
            _ => reverse,
        };
        self.emit(GuestDiagnostic {
            kind,
            cpu: GuestCpu::W65C816,
            access: if read {
                GuestAccess::Read
            } else {
                GuestAccess::Write
            },
            address: a,
            at: at.edge,
            cause: None,
            detail: GuestDetail::SnesDma {
                source: source(engine),
                reverse,
                board: None,
            },
        });
    }

    fn ppu(&mut self, kind: Kind, beat: BusBeat, requested: u32, actual: Option<u32>) {
        if let Some(raster) = beat.raster_write {
            self.bus_diagnostic(
                kind,
                beat,
                u32::from(raster.register),
                GuestDetail::SnesPpu {
                    source: source(beat.source),
                    v: raster.v,
                    h: raster.dot,
                    h_clock: raster.h_clock,
                    requested,
                    actual,
                },
            );
        }
    }

    fn bus_diagnostic(&mut self, kind: Kind, beat: BusBeat, address: u32, detail: GuestDetail) {
        self.emit(GuestDiagnostic {
            kind,
            cpu: GuestCpu::W65C816,
            access: if beat.write {
                GuestAccess::Write
            } else {
                GuestAccess::Read
            },
            address,
            at: beat.at.edge,
            cause: (beat.write && !beat.dma).then_some(GuestCause {
                pc: self.cpu_pc,
                address: beat.address,
                value: u32::from(beat.data),
                at: beat.at.edge,
            }),
            detail,
        });
    }

    fn echo(&mut self, at: Time, address: u16) {
        let byte = usize::from(address);
        if let Some(initialised) = &mut self.initialised {
            initialised.aram[byte] = true;
        }
        if self.fetched[byte] {
            self.emit(GuestDiagnostic {
                kind: Kind::SnesEchoCodeOverlap,
                cpu: GuestCpu::Spc700,
                access: GuestAccess::Write,
                address: u32::from(address),
                at: at.edge,
                cause: None,
                detail: GuestDetail::None,
            });
        }
    }

    pub(super) fn spc(
        &mut self,
        at: Time,
        cycle: SpcCycle,
        role: SpcCycleRole,
        ipl: bool,
        aram_writable: bool,
    ) {
        match cycle {
            SpcCycle::Write(address, _value) => {
                if aram_writable && let Some(initialised) = &mut self.initialised {
                    initialised.aram[usize::from(address)] = true;
                }
            }
            SpcCycle::Read(address, _)
                if role != SpcCycleRole::DummyRead
                    && !((0xf0..=0xff).contains(&address) || ipl && address >= 0xffc0) =>
            {
                let byte = usize::from(address);
                let fetch = matches!(role, SpcCycleRole::OpcodeFetch | SpcCycleRole::OperandFetch);
                if fetch {
                    self.fetched[byte] = true;
                }
                if self.initialised.as_ref().is_some_and(|i| !i.aram[byte]) {
                    self.spc_uninitialised(at, address, fetch);
                }
            }
            _ => {}
        }
    }

    fn spc_uninitialised(&mut self, at: Time, address: u16, fetch: bool) {
        self.emit(GuestDiagnostic {
            kind: Kind::SnesUninitialised,
            cpu: GuestCpu::Spc700,
            access: if fetch {
                GuestAccess::Fetch
            } else {
                GuestAccess::Read
            },
            address: u32::from(address),
            at: at.edge,
            cause: None,
            detail: GuestDetail::SnesStorage {
                memory: "ARAM",
                source: SnesFaultSource::Cpu,
            },
        });
    }
}

fn consumes(beat: BusBeat) -> bool {
    beat.dma
        || beat.write
        || matches!(
            beat.kind,
            Some(
                CpuCycleKind::ValidDataRead
                    | CpuCycleKind::ValidProgramRead
                    | CpuCycleKind::ValidProgramFetch
            )
        )
}

fn io(address: u32) -> Option<u16> {
    let [lo, hi, bank, _] = address.to_le_bytes();
    (bank & 0x40 == 0).then_some(u16::from_le_bytes([lo, hi]))
}

const fn source(source: BusSource) -> SnesFaultSource {
    match source {
        BusSource::Cpu => SnesFaultSource::Cpu,
        BusSource::Mdma(channel) => SnesFaultSource::Mdma(channel),
        BusSource::Hdma(channel) => SnesFaultSource::Hdma(channel),
    }
}
