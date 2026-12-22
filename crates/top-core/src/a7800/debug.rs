// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 exclusive debugger cuts using the board's ordered event stream.

use alloc::vec::Vec;
use top_bus::{
    a7800::A7800Device,
    av::{FrameSink, PixelCode, Span},
};
use top_time::{A7800Timebase, Time};

use crate::{Rewind, Slot, System, a2600::Retain};

use top_bus::a7800::A7800Probe as _;

use super::{
    A7800, BoardEvent, Machine, RunError,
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

impl System<A7800> {
    /// Advance to an exclusive cut, keeping output and journal entries once.
    /// The caller lends storage for discovery and the conditional equality
    /// check. Trace-only sessions can use `a7800_run_observed` directly.
    #[must_use]
    pub fn a7800_run_debug<O: DebugObserver>(
        &mut self,
        target: Time,
        output: &mut impl Retain,
        observer: &mut O,
        workspace: &mut DebugWorkspace,
    ) -> DebugRun<O::Reason> {
        match self.debug_run(target, output, observer, workspace) {
            Ok(run) => run,
            Err(error) => DebugRun {
                board: Err(error),
                hits: Vec::new(),
            },
        }
    }

    fn debug_run<O: DebugObserver>(
        &mut self,
        target: Time,
        output: &mut impl Retain,
        observer: &mut O,
        workspace: &mut DebugWorkspace,
    ) -> Result<DebugRun<O::Reason>, RunError> {
        let ceiling = self.live_target(target)?;
        let from = self.cut();
        let mut discovery = Discovery::new(ceiling);
        if from == target {
            return Ok(DebugRun {
                board: Ok(from),
                hits: discovery.hits,
            });
        }

        self.save(&mut workspace.entry).map_err(RunError::State)?;
        let guest = observer.guest_evidence();
        let entry = observer.mark();
        let prefix = output.mark();
        let mut board = self.run_board(
            Some(output),
            Trace {
                target: ceiling,
                guest,
                callback: Some(&mut |event, machine| discovery.event(observer, event, machine)),
            },
        );
        let overran = self.cut().edge > discovery.cut;
        if overran {
            observer.rewind(&entry);
            output.resume(prefix);
            self.restore_debug(&mut workspace.entry)?;
            let mut unused = Vec::new();
            board = self.run_board(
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

        let cut = self.cut();
        // An overrun already supplied all the events at the reported edge.
        // On a clean pass only the pending edge can add ties.
        if !overran
            && cut.edge == discovery.cut
            && A7800Timebase::is_live(Time::a7800(cut.edge.saturating_add(1)))
            && self.machine.sys.has_debug_edge(cut.edge)
        {
            if let Err(error) = self.save(&mut workspace.equality) {
                observer.rewind(&entry);
                output.resume(prefix);
                self.restore_debug(&mut workspace.entry)?;
                return Err(RunError::State(error));
            }
            let mark = observer.mark();
            let equality = self.run_board(
                Some(&mut EqualitySink(output.wants_pixels())),
                Trace {
                    target: cut.edge + 1,
                    guest,
                    callback: Some(&mut |event, machine| discovery.event(observer, event, machine)),
                },
            );
            observer.rewind(&mark);
            if let Err(error) = self.restore_debug(&mut workspace.equality) {
                observer.rewind(&entry);
                output.resume(prefix);
                self.restore_debug(&mut workspace.entry)?;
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

    fn restore_debug(&mut self, slot: &mut Slot<Machine>) -> Result<(), RunError> {
        top_state::load(&mut self.machine, slot).map_err(|error| {
            self.machine.begin_provisional();
            RunError::State(error)
        })
    }
}

/// Passive sampled input levels, following the currently selected board mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputPins {
    pub port_a: u8,
    pub switches: u8,
    pub triggers: u8,
}

impl System<A7800> {
    /// The current slot's original grant edge and decode, for capture attached
    /// between the grant and the device strobe.
    #[must_use]
    pub fn a7800_debug_cpu_slot(&self) -> Option<BoardEvent> {
        self.machine.sys.cpu_slot_event()
    }

    #[must_use]
    pub fn a7800_input_pins(&self) -> InputPins {
        let bus = &self.machine.sys.bus;
        InputPins {
            port_a: bus.swcha(),
            switches: bus.ports.switches,
            triggers: bus
                .ports
                .trigger_pins(bus.riot.registers, bus.control.tia_video()),
        }
    }

    /// The SALLY opcode boundary, including an opcode granted but not yet strobed.
    #[must_use]
    pub fn a7800_opcode_boundary(&self) -> Option<(u16, bool)> {
        let cpu = &self.machine.sys.cpu;
        cpu.debug_between_instructions()
            .then(|| (cpu.registers().pc, cpu.at_instruction_boundary()))
    }

    /// The stripped cartridge byte currently visible to SALLY at this address.
    #[must_use]
    pub fn a7800_rom_offset(&self, address: u16) -> Option<usize> {
        let bus = &self.machine.sys.bus;
        let decode = super::Decode::new(bus.control, address, super::BusMaster::Sally, true);
        if decode.target == super::BoardTarget::Cart {
            bus.debug_cart_rom(super::BusMaster::Sally, decode.address)
        } else {
            None
        }
    }

    /// Device addresses are register offsets for MARIA and TIA, RIOT-local
    /// offsets for RIOT, and logical bus addresses for Sally, cart and POKEY.
    #[must_use]
    pub fn a7800_device_byte(&self, device: A7800Device, address: u16) -> Option<u8> {
        EventInspection {
            machine: &self.machine.sys,
            at: self.cut().edge,
        }
        .byte(device, u32::from(address))
    }

    /// Storage length for an inspection region. Register holes are
    /// accounted for separately by `a7800_debug_region_byte`.
    #[must_use]
    pub fn a7800_debug_region_len(&self, region: super::MemoryRegion) -> Option<usize> {
        use super::MemoryRegion::{Maria, RiotIo, TiaShadow};
        match region {
            Maria | RiotIo | TiaShadow => Some(32),
            _ => self.a7800_debug_storage(region).map(<[u8]>::len),
        }
    }

    #[must_use]
    pub fn a7800_debug_region_byte(
        &self,
        region: super::MemoryRegion,
        offset: usize,
    ) -> Option<u8> {
        use super::MemoryRegion::{Maria, RiotIo, TiaShadow};
        match region {
            Maria if offset < 32 => {
                self.a7800_device_byte(A7800Device::Maria, u16::try_from(offset).ok()?)
            }
            RiotIo if offset < 32 => {
                self.a7800_device_byte(A7800Device::Riot, 0x280 + u16::try_from(offset).ok()?)
            }
            TiaShadow => {
                let tia = &self.machine.sys.bus.tia;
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
            _ => self.a7800_debug_storage(region)?.get(offset).copied(),
        }
    }

    fn a7800_debug_storage(&self, region: super::MemoryRegion) -> Option<&[u8]> {
        use super::MemoryRegion::{
            Bios, CartridgeRam, CartridgeRom, ConsoleRam, HscRom, HscSram, Maria, RiotIo, RiotRam,
            TiaShadow, XmRam,
        };
        let bus = &self.machine.sys.bus;
        match region {
            ConsoleRam => Some(bus.ram.bytes()),
            RiotRam => Some(bus.riot.ram.bytes()),
            CartridgeRom => Some(self.a7800_cartridge().rom_bytes()),
            CartridgeRam => self.a7800_cartridge().ram_bytes(),
            Bios => Some(bus.bios.bytes()),
            HscRom => bus.hsc.as_ref()?.rom(),
            HscSram => self.a7800_hsc_sram(),
            // #719 supplies the physical XM storage here.
            XmRam | RiotIo | Maria | TiaShadow => None,
        }
    }

    #[must_use]
    pub fn a7800_debug_write_location(&self, address: u16) -> Option<super::MemoryLocation> {
        let bus = &self.machine.sys.bus;
        bus.debug_memory(
            super::Decode::new(bus.control, address, super::BusMaster::Sally, false),
            super::BusMaster::Sally,
            false,
        )
    }

    #[must_use]
    pub fn a7800_tia_sound(&self) -> super::TiaSoundView {
        self.machine.sys.bus.tia.audio.view()
    }

    #[must_use]
    pub fn a7800_jammed(&self) -> bool {
        self.machine.sys.cpu.jammed()
    }

    #[must_use]
    pub fn a7800_line_ram(&self) -> &[u8] {
        self.machine.sys.line_ram.bytes()
    }

    #[must_use]
    pub fn a7800_bios_rom(&self) -> &[u8] {
        self.machine.sys.bus.bios.bytes()
    }
}
