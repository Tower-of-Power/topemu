// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS memory inspection: the PIA, the map PORTB and the cartridge
//! select, the ROMs, and the last guest write to DRAM and to the PIA. A ROM
//! view shows the whole ROM, mapped or not, with any ROM patches applied.
//!
//! Last-writer coverage is opt-in and starts when it is enabled. A load, a
//! rewind or a power cycle starts it again. A write of an interrupt sequence
//! has no instruction, so its origin is unknown.

use alloc::{vec, vec::Vec};

use top_core::{
    CycleKind, ProbeEvent, Time,
    a8::{
        Io, Machine, Region,
        debug::{BASIC, CARTRIDGE, GAME, OS, PiaPort, RAM},
    },
    a5200::debug_bus::Context,
    cartridge::a8::Select,
};
use top_host_api::{
    A8FaultsView, A8MapRange, A8PiaPort, A8ProbeExt, A8Storage, A8SystemView, AddressSpace,
    AppliedWrite, DebugError, LastWriter, WriterOrigin,
};

use super::{
    A8Session,
    debug::{BUS, SALLY},
};

pub(super) const DRAM: AddressSpace = AddressSpace(1);
pub(super) const PIA_WRITES: AddressSpace = AddressSpace(2);
const FIXED_SPACES: [(AddressSpace, &str); 3] = [
    (BUS, "CPU bus"),
    (DRAM, "DRAM"),
    (PIA_WRITES, "PIA write shadow"),
];
/// Each ROM view and the probe backing space it shows.
const ROMS: [(AddressSpace, &str, u8); 4] = [
    (AddressSpace(3), "OS ROM", OS),
    (AddressSpace(4), "BASIC ROM", BASIC),
    (AddressSpace(5), "Built-in game ROM", GAME),
    (AddressSpace(6), "Cartridge ROM", CARTRIDGE),
];

pub(super) const CART_ROM: AddressSpace = ROMS[3].0;

/// CDL storage IDs, matching the corresponding physical memory views.
pub(super) fn coverage_spaces(
    machine: &Machine,
) -> impl Iterator<Item = (u8, AddressSpace, usize)> + '_ {
    core::iter::once((RAM, DRAM, machine.ram().len())).chain(
        ROMS.into_iter()
            .filter_map(|(space, _, backing)| Some((backing, space, machine.rom(backing)?.len()))),
    )
}

const CPU_LEN: u64 = 0x1_0000;
// PORTA, PORTB, PACTL and PBCTL, in address order.
const PIA_LEN: usize = 4;
const DRAM_LEN: usize = 0x1_0000;
const PORTB: u64 = 1;

/// The spaces of this machine. A ROM that is not fitted has none.
pub(super) fn spaces(machine: &Machine) -> Vec<(AddressSpace, &'static str)> {
    let roms = ROMS
        .into_iter()
        .filter(|&(_, _, backing)| machine.rom(backing).is_some())
        .map(|(space, name, _)| (space, name));
    FIXED_SPACES.into_iter().chain(roms).collect()
}

pub(super) fn is_rom(space: AddressSpace) -> bool {
    ROMS.iter().any(|&(rom, _, _)| rom == space)
}

fn writer_index(space: AddressSpace, offset: u64) -> Option<usize> {
    let offset = usize::try_from(offset).ok()?;
    match space {
        DRAM => (offset < DRAM_LEN).then_some(offset),
        PIA_WRITES => (offset < PIA_LEN).then_some(DRAM_LEN + offset),
        _ => None,
    }
}

/// The last write to each tracked byte. Lives in the observer, so a discarded
/// cut takes its writes back.
pub(super) struct Writers {
    from: Time,
    through: Time,
    bytes: Vec<Option<AppliedWrite>>,
    pending: Vec<(usize, AppliedWrite)>,
    pc: Option<u32>,
}

impl Writers {
    pub(super) fn new(cut: Time) -> Self {
        Self {
            from: cut,
            through: cut,
            bytes: vec![None; DRAM_LEN + PIA_LEN],
            pending: Vec::new(),
            pc: None,
        }
    }

    pub(super) fn probe<P>(&mut self, event: &ProbeEvent, ctx: &Context<P>) {
        match *event {
            ProbeEvent::Insn { pc, .. } => self.pc = Some(pc),
            ProbeEvent::InsnEnd { .. } | ProbeEvent::HandlerEntry { .. } => self.pc = None,
            ProbeEvent::After {
                addr,
                kind: CycleKind::Write,
                data,
                at,
                ..
            } => {
                let target = match ctx.backing {
                    Some(backing) if backing.space == RAM => (DRAM, u64::from(backing.offset)),
                    _ if addr & 0xff00 == 0xd300 => (PIA_WRITES, u64::from(addr & 3)),
                    _ => return,
                };
                if let Some(index) = writer_index(target.0, target.1) {
                    self.pending.push((
                        index,
                        AppliedWrite {
                            origin: self.pc.map_or(WriterOrigin::Unknown, |pc| {
                                WriterOrigin::Instruction { pc }
                            }),
                            source: SALLY,
                            lanes: 0,
                            value: u64::from(data),
                            at: Time::md(at),
                        },
                    ));
                }
            }
            _ => {}
        }
    }

    /// A poked register file belongs to no instruction seen so far.
    pub(super) const fn forget_instruction(&mut self) {
        self.pc = None;
    }

    pub(super) fn mark(&self) -> (usize, Option<u32>) {
        (self.pending.len(), self.pc)
    }

    pub(super) fn rewind(&mut self, (writes, pc): (usize, Option<u32>)) {
        self.pending.truncate(writes);
        self.pc = pc;
    }

    /// Keep the writes of a finished run.
    pub(super) fn commit(&mut self, cut: Time) {
        for (index, write) in self.pending.drain(..) {
            self.bytes[index] = Some(write);
        }
        self.through = cut;
    }

    fn get(&self, index: usize) -> LastWriter {
        let (from, through) = (self.from, self.through);
        self.bytes[index].map_or(
            LastWriter::UnknownBeforeCoverage { from, through },
            |write| LastWriter::Covered {
                from,
                through,
                write,
            },
        )
    }
}

fn storage(region: Region, bank: impl FnOnce() -> Option<u8>) -> A8Storage {
    match region {
        Region::Ram(_) => A8Storage::Ram,
        Region::Os(_) => A8Storage::Os,
        Region::SelfTest(_) => A8Storage::SelfTest,
        Region::Basic(_) => A8Storage::Basic,
        Region::Game(_) => A8Storage::Game,
        Region::Cartridge(Select::Control) => A8Storage::CartridgeControl,
        Region::Cartridge(_) => A8Storage::Cartridge { bank: bank() },
        Region::Io(Io::Gtia(_)) => A8Storage::Gtia,
        Region::Io(Io::Pokey(_)) => A8Storage::Pokey,
        Region::Io(Io::Pia(_)) => A8Storage::Pia,
        Region::Io(Io::Antic(_)) => A8Storage::Antic,
        Region::Io(Io::Expansion) => A8Storage::Expansion,
    }
}

impl A8Session {
    fn writers(&self) -> Option<&Writers> {
        self.staging.inspect.as_ref()?.obs.writers.as_ref()
    }

    pub(super) fn tracks_writers(&self) -> bool {
        self.writers().is_some()
    }

    pub(super) fn writer(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Result<LastWriter, DebugError> {
        let index = writer_index(space, offset).ok_or(DebugError::InvalidTarget)?;
        self.writers()
            .map(|writers| writers.get(index))
            .ok_or(DebugError::Unavailable)
    }

    /// The tracked byte behind a debugger view of memory.
    pub(super) fn writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        if space != BUS {
            return writer_index(space, address).map(|_| (space, address));
        }
        match self.system.machine().region(u16::try_from(address).ok()?) {
            Region::Ram(offset) => Some((DRAM, u64::from(offset))),
            Region::Io(Io::Pia(_)) => Some((PIA_WRITES, address & 3)),
            _ => None,
        }
    }

    /// The bytes of a DRAM or ROM view.
    fn physical(&self, space: AddressSpace) -> Option<&[u8]> {
        if space == DRAM {
            return Some(self.dram());
        }
        let &(_, _, backing) = ROMS.iter().find(|(rom, _, _)| *rom == space)?;
        self.system.machine().rom(backing)
    }

    pub(super) fn space_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            BUS => Some(CPU_LEN),
            PIA_WRITES => Some(PIA_LEN as u64),
            _ => self.physical(space).map(|bytes| bytes.len() as u64),
        }
    }

    pub(super) fn peek_physical(&self, space: AddressSpace, offset: u64) -> Result<u8, DebugError> {
        if let Some(bytes) = self.physical(space) {
            return usize::try_from(offset)
                .ok()
                .and_then(|offset| bytes.get(offset).copied())
                .ok_or(DebugError::InvalidTarget);
        }
        match self.writer(space, offset)? {
            LastWriter::Covered { write, .. } => Ok(write.value.to_le_bytes()[0]),
            LastWriter::UnknownBeforeCoverage { .. } => Err(DebugError::Unavailable),
        }
    }

    fn map_ranges(&self) -> Vec<A8MapRange> {
        let machine = self.system.machine();
        let mut ranges: Vec<A8MapRange> = Vec::new();
        // Every select of this board spans whole pages.
        for page in 0..=u8::MAX {
            let first = u16::from_be_bytes([page, 0]);
            let last = first | 0xff;
            let storage = storage(machine.region(first), || {
                machine
                    .backing(first)
                    .and_then(|backing| u8::try_from(backing.bank).ok())
            });
            match ranges.last_mut() {
                Some(range) if range.storage == storage => range.last = last,
                _ => ranges.push(A8MapRange {
                    first,
                    last,
                    storage,
                }),
            }
        }
        ranges
    }
}

impl A8ProbeExt for A8Session {
    fn a8_system(&self) -> Result<A8SystemView, DebugError> {
        self.admit_debug()?;
        let machine = self.system.machine();
        let port = |port: PiaPort| A8PiaPort {
            read: port.read,
            output: port.output,
            direction: port.direction,
            control: port.control,
            irq: port.irq,
        };
        Ok(A8SystemView {
            pia: machine.pia_ports(self.cut().edge).map(port),
            mapping: machine.mapping_levels(),
            portb_writer: self.writer(PIA_WRITES, PORTB).ok(),
            ranges: self.map_ranges(),
        })
    }

    fn a8_faults_tracking(&self) -> bool {
        self.tracks_faults()
    }

    fn set_a8_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.set_fault_tracking(enabled)
    }

    fn a8_faults_view(&self) -> Result<A8FaultsView, DebugError> {
        self.fault_view()
    }

    fn clear_a8_faults(&mut self) -> Result<(), DebugError> {
        self.clear_fault_view()
    }
}
