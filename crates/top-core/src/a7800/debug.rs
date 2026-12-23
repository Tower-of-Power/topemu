// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 exclusive debugger cuts using the board's ordered event stream.

use alloc::vec::Vec;
use top_bus::{
    a7800::A7800Device,
    av::{FrameSink, PixelCode, Retain, Span},
};
use top_time::{A7800Timebase, Time};

use crate::{Rewind, Slot, System};

use top_bus::a7800::A7800Probe as _;

use super::{
    A7800, A7800DebugExt, A7800Memory, A7800MemoryChange, A7800MemoryWrite, A7800MutationError,
    A7800RegisterChange, BoardEvent, CartridgeInspect, DebugRegister, Machine, RunError,
    live_target, owner, run_board,
    slots::{Trace, TraceControl},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugPhase {
    Before,
    After,
}

#[derive(Clone, Copy, Debug)]
pub struct DebugMatch<R> {
    pub rule: u64,
    pub phase: DebugPhase,
    pub reason: R,
}

#[derive(Clone, Copy, Debug)]
pub struct DebugHit<R> {
    pub event: BoardEvent,
    pub rule: u64,
    pub pending: bool,
    pub reason: R,
}

/// Debugger-only journal and rule evaluation. The board sees one erased
/// callback, regardless of the observer or the number of enabled pages.
pub trait DebugObserver: Rewind {
    type Reason: Copy;

    /// Request the evidence used by guest diagnostics.
    fn guest_evidence(&self) -> bool {
        false
    }

    /// Record the event. When matching is enabled, append every matching rule
    /// at this occurrence to the supplied scratch vector.
    fn event(
        &mut self,
        event: BoardEvent,
        matching: bool,
        inspection: Option<&dyn top_bus::a7800::A7800Probe>,
        matches: &mut Vec<DebugMatch<Self::Reason>>,
    );
}

struct EventInspection<'a> {
    machine: &'a super::Machine,
    at: u64,
}

impl top_bus::a7800::A7800Probe for EventInspection<'_> {
    fn byte(&self, device: A7800Device, address: u32) -> Option<u8> {
        let address = u16::try_from(address).ok()?;
        let bus = &self.machine.bus;
        match device {
            A7800Device::Sally => Some(self.machine.peek(
                super::Decode::new(bus.control, address, super::BusMaster::Sally, true),
                address,
                super::BusMaster::Sally,
                self.at,
            )),
            A7800Device::Maria => self.machine.maria.inspect_register(address),
            A7800Device::Tia if address <= 13 => Some(bus.tia_read(address, self.at)),
            A7800Device::Riot if address < 128 || (0x280..=0x29f).contains(&address) => {
                Some(bus.riot.peek(address, bus.swcha(), bus.ports.switches))
            }
            A7800Device::Pokey => bus.sound.inspect_register(address),
            A7800Device::Cartridge => {
                if let Some(cart) = &bus.compat_cart {
                    use top_a2600::cart::Cartridge;
                    Some(cart.peek(address & 0x1fff, bus.residue))
                } else {
                    bus.cart.read(super::BusMaster::Sally, address)
                }
            }
            A7800Device::Expansion => match &bus.xm {
                Some(xm) => xm.read(bus.hsc.as_ref()?, address, super::BusMaster::Sally),
                None => bus.hsc.as_ref()?.read(address),
            },
            A7800Device::Tia | A7800Device::Riot => None,
        }
    }

    fn beam(&self) -> Option<(u16, u16)> {
        if self.machine.bus.control.fallback() {
            let timing = self.machine.bus.tia.video.timing;
            return Some((timing.position(), timing.raster()));
        }
        let within = self.at % self.machine.parameters.timebase.maria_field();
        let line = within / top_time::A7800Timebase::MARIA_LINE;
        let dot = within % top_time::A7800Timebase::MARIA_LINE / top_time::A7800Timebase::MARIA_DOT;
        Some((u16::try_from(dot).ok()?, u16::try_from(line).ok()?))
    }

    fn zone(&self) -> Option<u16> {
        self.machine
            .maria
            .display_dma()
            .then(|| self.machine.maria.zone().dll)
    }

    fn frame(&self) -> Option<u64> {
        Some(self.machine.board.boundary.map_or(0, |b| b.sequence))
    }
}

pub struct DebugWorkspace {
    entry: Slot<Machine>,
    equality: Slot<Machine>,
}

impl DebugWorkspace {
    #[must_use]
    pub fn new(system: &System<A7800>) -> Self {
        Self {
            entry: system.slot(),
            equality: system.slot(),
        }
    }
}

/// Board result at the retained cut and all debugger hits at that cut. A
/// boundary or device stop may coincide with debugger hits.
pub struct DebugRun<R> {
    pub board: Result<Time, RunError>,
    pub hits: Vec<DebugHit<R>>,
}

struct Discovery<R> {
    cut: u64,
    matches: Vec<DebugMatch<R>>,
    hits: Vec<DebugHit<R>>,
}

impl<R: Copy> Discovery<R> {
    fn new(ceiling: u64) -> Self {
        Self {
            cut: ceiling,
            matches: Vec::new(),
            hits: Vec::new(),
        }
    }

    fn event(
        &mut self,
        observer: &mut impl DebugObserver<Reason = R>,
        event: BoardEvent,
        machine: Option<&super::Machine>,
    ) -> TraceControl {
        let view = machine.map(|machine| EventInspection {
            machine,
            at: event.edge(),
        });
        observer.event(
            event,
            true,
            view.as_ref()
                .map(|view| view as &dyn top_bus::a7800::A7800Probe),
            &mut self.matches,
        );
        let ceiling = self.cut;
        let at = event.edge();
        for candidate in self.matches.drain(..) {
            let committed = candidate.phase == DebugPhase::After
                || matches!(
                    event,
                    BoardEvent::CpuIssue {
                        after_completion: true,
                        ..
                    }
                );
            let cut = at + u64::from(committed);
            if cut < self.cut {
                self.cut = cut;
                self.hits.clear();
            }
            if cut == self.cut {
                self.hits.push(DebugHit {
                    event,
                    rule: candidate.rule,
                    pending: !committed,
                    reason: candidate.reason,
                });
            }
        }
        if self.cut < ceiling {
            TraceControl::Ceiling(self.cut)
        } else {
            TraceControl::Continue
        }
    }
}

/// Discard output during the equality check while preserving video-dependent
/// device stops.
struct EqualitySink(bool);

impl FrameSink for EqualitySink {
    fn wants_pixels(&self) -> bool {
        self.0
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {}
}

fn debug_run<O: DebugObserver>(
    system: &mut System<A7800>,
    target: Time,
    output: &mut impl Retain,
    observer: &mut O,
    workspace: &mut DebugWorkspace,
) -> Result<DebugRun<O::Reason>, RunError> {
    let ceiling = live_target(system, target)?;
    let from = system.cut();
    let mut discovery = Discovery::new(ceiling);
    if from == target {
        return Ok(DebugRun {
            board: Ok(from),
            hits: discovery.hits,
        });
    }

    system.save(&mut workspace.entry).map_err(RunError::State)?;
    let guest = observer.guest_evidence();
    let entry = observer.mark();
    let prefix = output.mark();
    let mut board = run_board(
        system,
        Some(output),
        Trace {
            target: ceiling,
            guest,
            callback: Some(&mut |event, machine| discovery.event(observer, event, machine)),
        },
    );
    let overran = system.cut().edge > discovery.cut;
    if overran {
        observer.rewind(&entry);
        output.resume(prefix);
        restore_debug(system, &mut workspace.entry)?;
        let mut unused = Vec::new();
        board = run_board(
            system,
            Some(output),
            Trace {
                target: discovery.cut,
                guest,
                callback: Some(&mut |event, _| {
                    observer.event(event, false, None, &mut unused);
                    TraceControl::Continue
                }),
            },
        );
    }

    let cut = system.cut();
    // An overrun already supplied all the events at the reported edge.
    // On a clean pass only the pending edge can add ties.
    if !overran
        && cut.edge == discovery.cut
        && A7800Timebase::is_live(Time::a7800(cut.edge.saturating_add(1)))
        && system.machine().has_debug_edge(cut.edge)
    {
        if let Err(error) = system.save(&mut workspace.equality) {
            observer.rewind(&entry);
            output.resume(prefix);
            restore_debug(system, &mut workspace.entry)?;
            return Err(RunError::State(error));
        }
        let mark = observer.mark();
        let equality = run_board(
            system,
            Some(&mut EqualitySink(output.wants_pixels())),
            Trace {
                target: cut.edge + 1,
                guest,
                callback: Some(&mut |event, machine| discovery.event(observer, event, machine)),
            },
        );
        observer.rewind(&mark);
        if let Err(error) = restore_debug(system, &mut workspace.equality) {
            observer.rewind(&entry);
            output.resume(prefix);
            restore_debug(system, &mut workspace.entry)?;
            return Err(error);
        }
        if matches!(equality, Err(RunError::Stopped { cut: at, .. }) if at == cut) {
            board = equality;
        }
    }
    discovery
        .hits
        .retain(|hit| hit.event.edge() + u64::from(!hit.pending) == cut.edge);
    Ok(DebugRun {
        board,
        hits: discovery.hits,
    })
}

fn restore_debug(system: &mut System<A7800>, slot: &mut Slot<Machine>) -> Result<(), RunError> {
    let mut access = system.access(&owner::KEY);
    access.restore_recovery(slot).map_err(|error| {
        // Keep the machine provisional: it stands at no known cut.
        let _ = access.begin_pass();
        RunError::State(error)
    })
}

/// Passive sampled input levels, following the currently selected board mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputPins {
    pub port_a: u8,
    pub switches: u8,
    pub triggers: u8,
}

impl Machine {
    fn debug_storage(&self, region: super::MemoryRegion) -> Option<&[u8]> {
        use super::MemoryRegion::{
            Bios, CartridgeRam, CartridgeRom, ConsoleRam, HscRom, HscSram, Maria, RiotIo, RiotRam,
            TiaShadow, XmRam,
        };
        let bus = &self.bus;
        match region {
            ConsoleRam => Some(bus.ram.bytes()),
            RiotRam => Some(bus.riot.ram.bytes()),
            CartridgeRom => Some(bus.rom_bytes()),
            CartridgeRam => bus.ram_bytes(),
            Bios => Some(bus.bios.bytes()),
            HscRom => bus.hsc.as_ref()?.rom(),
            HscSram => self.hsc_sram(),
            // #719 supplies the physical XM storage here.
            XmRam | RiotIo | Maria | TiaShadow => None,
        }
    }
}

impl A7800DebugExt for System<A7800> {
    fn a7800_run_debug<O: DebugObserver>(
        &mut self,
        target: Time,
        output: &mut impl Retain,
        observer: &mut O,
        workspace: &mut DebugWorkspace,
    ) -> DebugRun<O::Reason> {
        match debug_run(self, target, output, observer, workspace) {
            Ok(run) => run,
            Err(error) => DebugRun {
                board: Err(error),
                hits: Vec::new(),
            },
        }
    }

    fn a7800_debug_cpu_slot(&self) -> Option<BoardEvent> {
        self.machine().cpu_slot_event()
    }

    fn a7800_input_pins(&self) -> InputPins {
        let bus = &self.machine().bus;
        InputPins {
            port_a: bus.swcha(),
            switches: bus.ports.switches,
            triggers: bus
                .ports
                .trigger_pins(bus.riot.registers, bus.control.tia_video()),
        }
    }

    fn a7800_opcode_boundary(&self) -> Option<(u16, bool)> {
        let cpu = &self.machine().cpu;
        cpu.debug_between_instructions()
            .then(|| (cpu.registers().pc, cpu.at_instruction_boundary()))
    }

    fn a7800_rom_offset(&self, address: u16) -> Option<usize> {
        let bus = &self.machine().bus;
        let decode = super::Decode::new(bus.control, address, super::BusMaster::Sally, true);
        if decode.target == super::BoardTarget::Cart {
            bus.debug_cart_rom(super::BusMaster::Sally, decode.address)
        } else {
            None
        }
    }

    fn a7800_device_byte(&self, device: A7800Device, address: u16) -> Option<u8> {
        EventInspection {
            machine: self.machine(),
            at: self.cut().edge,
        }
        .byte(device, u32::from(address))
    }

    fn a7800_debug_region_len(&self, region: super::MemoryRegion) -> Option<usize> {
        use super::MemoryRegion::{Maria, RiotIo, TiaShadow};
        match region {
            Maria | RiotIo | TiaShadow => Some(32),
            _ => self.machine().debug_storage(region).map(<[u8]>::len),
        }
    }

    fn a7800_debug_region_byte(&self, region: super::MemoryRegion, offset: usize) -> Option<u8> {
        use super::MemoryRegion::{Maria, RiotIo, TiaShadow};
        match region {
            Maria if offset < 32 => {
                self.a7800_device_byte(A7800Device::Maria, u16::try_from(offset).ok()?)
            }
            RiotIo if offset < 32 => {
                self.a7800_device_byte(A7800Device::Riot, 0x280 + u16::try_from(offset).ok()?)
            }
            TiaShadow => {
                let tia = &self.machine().bus.tia;
                if let Some([register, value]) = tia.pending
                    && offset == usize::from(register)
                {
                    return Some(value);
                }
                let [a, b] = tia.audio.view().channels;
                match offset {
                    1 => Some(tia.video.timing.vblank_pins()),
                    0x15 => Some(a.control),
                    0x16 => Some(b.control),
                    0x17 => Some(a.frequency),
                    0x18 => Some(b.frequency),
                    0x19 => Some(a.volume),
                    0x1a => Some(b.volume),
                    _ => None,
                }
            }
            _ => self.machine().debug_storage(region)?.get(offset).copied(),
        }
    }

    fn a7800_debug_write_location(&self, address: u16) -> Option<super::MemoryLocation> {
        let bus = &self.machine().bus;
        bus.debug_memory(
            super::Decode::new(bus.control, address, super::BusMaster::Sally, false),
            super::BusMaster::Sally,
            false,
        )
    }

    fn a7800_tia_sound(&self) -> super::TiaSoundView {
        self.machine().bus.tia.audio.view()
    }

    fn a7800_jammed(&self) -> bool {
        self.machine().cpu.jammed()
    }

    fn a7800_line_ram(&self) -> &[u8] {
        self.machine().line_ram.bytes()
    }

    fn a7800_bios_rom(&self) -> &[u8] {
        self.machine().bus.bios.bytes()
    }

    fn a7800_debug_epoch(&self) -> u64 {
        self.debug_epoch()
    }

    fn a7800_memory(&self, space: A7800Memory) -> Option<&[u8]> {
        self.machine().memory(space)
    }

    fn a7800_debug_write(
        &mut self,
        writes: &[A7800MemoryWrite],
    ) -> Result<Vec<A7800MemoryChange>, A7800MutationError> {
        self.access(&owner::KEY).edit_with(
            |_| A7800MutationError::Provisional,
            |machine| machine.debug_write(writes),
        )
    }

    fn a7800_debug_register(&self, register: DebugRegister) -> u16 {
        self.machine().cpu.debug_register(register)
    }

    fn a7800_debug_quiescent(&self) -> bool {
        self.state().canonical().is_ok() && self.machine().debug_quiescent()
    }

    fn a7800_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<A7800RegisterChange>, A7800MutationError> {
        self.access(&owner::KEY).edit_with(
            |_| A7800MutationError::Provisional,
            |machine| machine.debug_poke(pokes),
        )
    }
}
