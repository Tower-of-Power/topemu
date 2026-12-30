// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
#[cfg(test)]
use top_bus::Flow;
use top_bus::av::{AudioSink, FrameSink};
use top_bus::{Observer, ProbeEvent, SourceId};
use top_state::Slot;
use top_time::{DomainId, Time};

use crate::exec::{
    Execution, Hit, Pass, Receipt, ReceiptUpdate, Receipts, RunMark, flatten, site_order, take_ties,
};
use crate::{Composition, Inspect, Rewind, RuleMatch, RunOutcome, StopRequest, StopSite, System};

use super::{Md, MdMachine, OWNER_KEY};

type Matches<R> = Vec<RuleMatch<R>>;

struct PassResult<R> {
    cut: u64,
    hits: Vec<Hit<Matches<R>>>,
    receipts: ReceiptUpdate,
    fault: Option<crate::DeviceStop>,
    provisional: bool,
    check_equality: bool,
    audit_error: Option<crate::AuditError>,
}

pub(super) mod activity;
pub(crate) use activity::M68kPhaseRegisters;

/// A memory space a debug mutation may name (A0-mut §3). `Rom` is named
/// only so it can be refused explicitly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugMemorySpace {
    WorkRam,
    SoundRam,
    Vram,
    Cram,
    Vsram,
    Sram,
    Rom,
    M68000,
    Z80,
}

/// One contiguous submitted byte range for [`System::debug_write_memory`].
/// For physical spaces `address` is a byte offset into backing storage;
/// for `M68000`/`Z80` it is a logical CPU address, resolved to RAM
/// backing only.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugMemoryWrite {
    pub space: DebugMemorySpace,
    pub address: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted transaction: the submitted space and
/// address, with the exact stored before/after images (post-masking).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugMemoryChange {
    pub space: DebugMemorySpace,
    pub address: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// One register a debugger poke may name, on either CPU (§4.1/§4.2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugRegisterId {
    M68k(top_m68000::DebugRegister),
    Z80(top_z80::DebugRegister),
}

/// One submitted register poke for [`System::debug_poke_registers`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugRegisterPoke {
    pub id: DebugRegisterId,
    pub value: u64,
}

/// One changed register of an admitted poke batch: the projected
/// before/after values (post-masking). 68000 stack-pointer changes are
/// recorded against the `USP`/`SSP` slots, which together with `SR`
/// determine the active `A7` exactly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugRegisterChange {
    pub id: DebugRegisterId,
    pub before: u64,
    pub after: u64,
}

/// Why [`System::debug_poke_registers`] refused. A refusal applies nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugRegisterPokeError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// Admissibility violation (position/run state), or an unreadable
    /// 68000 prefetch window on a PC poke.
    Unavailable,
    /// Direct poke to an internal prefetch/latch register.
    Refused,
    /// Value out of range (odd or >24-bit 68000 PC, `IM > 2`, oversized).
    InvalidTarget,
}

/// Why [`System::debug_write_memory`] refused. A refusal applies nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugWriteMemoryError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// Policy refusal: ROM/TMSS and device ports are never byte pokes.
    Refused,
    /// Absent SRAM, an unmapped target, an unreadable prefetch window
    /// or an instruction that has already consumed the edited opcode.
    Unavailable,
    /// An out-of-range address or overlapping writes in one batch.
    InvalidTarget,
}

/// Why a read-only debugger storage operand has no byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeekError {
    UnsupportedSpace,
    Unmapped,
    DevicePort,
    PartiallyDriven,
}

impl MdMachine {
    pub(crate) fn debug_cart_sram(&self) -> Option<&[u8]> {
        self.chips.slot.cart.native()?.debug_sram()
    }

    pub(crate) fn debug_sh_origins(
        &self,
        req: &top_bus::CycleReq,
    ) -> [top_bus::observe::MdCartByte; 4] {
        super::scheduler::Devices::sh_origins(&self.chips, req)
    }

    pub(crate) fn debug_cart_rom(&self) -> Option<&[u8]> {
        Some(self.chips.slot.cart.native()?.debug_rom())
    }

    /// Reuse the CPU bus selects without reading a device. Expansion addresses
    /// are already translated through the Z80 bridge at this point.
    pub(crate) fn debug_symbol_byte(
        &self,
        master: u8,
        address: u32,
        cd: Option<crate::mcd::Boot>,
        adapter: Option<(&crate::x32::map::Map, crate::x32::map::CartridgeSlot)>,
        expansion: impl FnOnce(
            crate::x32::decode::MdSelect,
            u32,
        ) -> Option<top_bus::observe::MdCartByte>,
    ) -> Option<top_bus::observe::MdCartByte> {
        use super::{
            decode::Target,
            scheduler::{Devices, ExpansionRoute},
        };
        use crate::x32::{decode::MdSelect, map::Select};
        use top_bus::observe::{MdCartByte as Byte, mars};
        let slot = match master {
            0 => crate::MasterSlot::M68000,
            1 => crate::MasterSlot::Z80,
            _ => return None,
        };
        let (mut req, route) = self.debug_expansion_request(slot, address)?;
        match route.expansion_select(&req, cd, adapter) {
            MdSelect::Host | MdSelect::X32(Select::Host) => {
                let mapped = self.chips.route(route, &req);
                match mapped.target {
                    Target::SoundRam => {
                        return Some(Byte::Storage(mars::SOUND, mapped.address & 0x1fff));
                    }
                    Target::WorkRam => {
                        return Some(Byte::Storage(mars::WORK, mapped.address & 0xffff));
                    }
                    Target::Cartridge => req.addr = mapped.address,
                    _ => return None,
                }
            }
            MdSelect::X32(Select::Cartridge(offset)) => {
                if adapter.is_some_and(|(_, slot)| slot.ram_board()) {
                    return None;
                }
                req.addr = offset;
            }
            select => return expansion(select, route.address),
        }
        // The PRO host placeholder is not a native cartridge.
        if self.pro().is_some() {
            return None;
        }
        let cart = self.chips.slot.cart.native()?;
        Some(cart.debug_cd_origins(&req)[0])
    }

    fn debug_bus_byte(
        &self,
        route: super::decode::Route,
        req: &top_bus::CycleReq,
        at: Time,
        storage_only: bool,
    ) -> Result<u8, PeekError> {
        use super::decode::Target;
        let cart = self.chips.slot.cart.native().expect("native MD cartridge");
        let index = route.address as usize;
        match route.target {
            Target::SoundRam => self.sound_ram().get(index & 0x1fff).copied(),
            Target::WorkRam => self.work_ram().get(index & 0xffff).copied(),
            Target::TmssRom => self.island.board.firmware_byte(index),
            Target::Cartridge if storage_only && cart.debug_port(route.address) => {
                return Err(PeekError::DevicePort);
            }
            Target::Cartridge => {
                let driven = cart.read_driven(
                    &top_bus::CycleReq {
                        addr: route.address,
                        ..*req
                    },
                    at,
                );
                match driven.mask {
                    0xff => Some(driven.data.to_le_bytes()[0]),
                    0 => None,
                    _ => return Err(PeekError::PartiallyDriven),
                }
            }
            Target::Open | Target::Float | Target::SoundFloat => None,
            _ => return Err(PeekError::DevicePort),
        }
        .ok_or(PeekError::Unmapped)
    }

    fn debug_expansion_request(
        &self,
        master: crate::MasterSlot,
        address: u32,
    ) -> Option<(top_bus::CycleReq, super::decode::Route)> {
        let limit = match master {
            crate::MasterSlot::M68000 => 0xff_ffff,
            crate::MasterSlot::Z80 => 0xffff,
            _ => return None,
        };
        if address > limit {
            return None;
        }
        let req = top_bus::CycleReq {
            master: master as u8,
            addr: address,
            size: top_bus::Size::Byte,
            kind: top_bus::CycleKind::Read,
            ..Default::default()
        };
        let route = self.island.board.route(&req);
        Some((req, route))
    }

    /// Use the cartridge board's own route, including the Z80 bank, RV holes
    /// and save lanes. Only the adapter's backed storage is lent by the caller.
    pub(crate) fn debug_32x_byte(
        &self,
        master: crate::MasterSlot,
        address: u32,
        at: Time,
        window: &super::AdapterWindow<'_>,
        storage: impl FnOnce(u32) -> Option<u8>,
    ) -> Option<u8> {
        use super::{decode::Target, scheduler::ExpansionRoute};
        use crate::x32::{
            decode::MdSelect,
            map::{CartridgeSlot, Select},
        };

        let (req, route) = self.debug_expansion_request(master, address)?;
        if let Some(pro) = self.pro()
            && let Some(mapped) = window.pro_route(route, &req, pro.bootable(), false)
        {
            if mapped.target != Target::Cartridge
                || (0xa1_3000..=0xa1_30ff).contains(&mapped.address)
            {
                return None;
            }
            return Some(
                pro.read(window.pro_offset(mapped.address), req.size)
                    .to_le_bytes()[0],
            );
        }
        let select =
            route.expansion_select(&req, None, Some((window.map, CartridgeSlot::Inserted)));
        if select == MdSelect::X32(Select::Adapter) {
            return storage(route.address);
        }
        let mapped = window.refine(&self.chips, route, &req, select);
        self.debug_bus_byte(mapped, &req, at, true).ok()
    }

    pub(crate) fn debug_expansion_byte(
        &self,
        master: crate::MasterSlot,
        address: u32,
        at: Time,
        cd: crate::mcd::Boot,
        adapter: Option<(&crate::x32::map::Map, crate::x32::map::CartridgeSlot)>,
        expansion: impl FnOnce(crate::x32::decode::MdSelect, u32, &top_bus::CycleReq) -> Option<u8>,
    ) -> Option<u8> {
        use super::scheduler::{Devices, ExpansionRoute};
        use crate::x32::{decode::MdSelect, map::Select};
        let (req, route) = self.debug_expansion_request(master, address)?;
        match route.expansion_select(&req, Some(cd), adapter) {
            MdSelect::Host | MdSelect::X32(Select::Host) => self
                .debug_bus_byte(self.chips.route(route, &req), &req, at, true)
                .ok(),
            select => expansion(select, route.address, &req),
        }
    }

    /// The RAM byte a CPU address selects with a Mega CD on the expansion port.
    /// Debugger use only, like the two functions after it.
    pub(crate) fn debug_expansion_ram(
        &self,
        master: crate::MasterSlot,
        address: u32,
        cd: crate::mcd::Boot,
        adapter: Option<(&crate::x32::map::Map, crate::x32::map::CartridgeSlot)>,
        expansion: impl FnOnce(crate::x32::decode::MdSelect, u32) -> Option<(top_state::MemId, usize)>,
    ) -> Option<(top_state::MemId, usize)> {
        use super::decode::Target;
        use super::scheduler::{Devices, ExpansionRoute};
        use crate::x32::decode::MdSelect;
        let req = top_bus::CycleReq {
            master: master as u8,
            addr: address,
            size: top_bus::Size::Byte,
            kind: top_bus::CycleKind::Read,
            ..Default::default()
        };
        let board = &self.island.board;
        let route = board.route(&req);
        match route.expansion_select(&req, Some(cd), adapter) {
            MdSelect::Host => {
                let route = self.chips.route(route, &req);
                let offset = route.address as usize;
                match route.target {
                    Target::WorkRam => Some((board.work.id(), offset & 0xffff)),
                    Target::SoundRam => Some((board.sound.id(), offset & 0x1fff)),
                    _ => None,
                }
            }
            select => expansion(select, route.address),
        }
    }

    pub(crate) fn debug_main_prefetch_edit(
        &self,
        changed: impl FnMut(u32) -> Option<u8>,
        peek: impl FnMut(u32) -> Option<u8>,
    ) -> Result<Option<top_m68000::DebugPrefetchEdit>, top_m68000::DebugPokeError> {
        self.island.main.debug_prefetch_edit(changed, peek)
    }

    pub(crate) fn debug_refill_main(&mut self, edit: &top_m68000::DebugPrefetchEdit) {
        self.island.main.debug_apply_prefetch_edit(edit);
    }

    pub(crate) fn debug_consumed_z80_bytes(&self) -> impl Iterator<Item = u32> {
        self.island.sound.debug_consumed_bytes().map(u32::from)
    }

    pub(crate) fn debug_md_pc(&self, master: crate::MasterSlot, owed: bool) -> Option<u32> {
        match master {
            crate::MasterSlot::M68000 => self
                .island
                .main
                .debug_location(owed)
                .map(|pc| pc & 0xff_ffff),
            crate::MasterSlot::Z80 => self.island.sound.debug_location(owed).map(u32::from),
            _ => None,
        }
    }

    pub(crate) fn debug_main_pc(&self) -> u32 {
        self.island.main.debug_pc() & 0xff_ffff
    }
}

impl System<Md> {
    /// Physical lane of a passive debugger lookup.
    #[must_use]
    pub fn debug_symbol_byte(
        &self,
        master: u8,
        address: u32,
    ) -> Option<top_bus::observe::MdCartByte> {
        self.machine()
            .debug_symbol_byte(master, address, None, None, |_, _| None)
    }

    /// Borrow the audio chips at a canonical native MD cut for immutable
    /// inspection. This does not perform a chip port read.
    #[must_use]
    pub fn debug_audio_chips(&self) -> Option<(&top_opn2::Opn2, &top_psg::Psg)> {
        if self.is_pbc() || self.state().canonical().is_err() {
            return None;
        }
        let chips = &self.machine().chips;
        Some((&chips.console.fm, &chips.console.psg))
    }

    /// The native cartridge's ROM image, independent of the current mapping.
    #[must_use]
    pub fn debug_cart_rom(&self) -> Option<&[u8]> {
        self.machine().debug_cart_rom()
    }

    /// Application order for equal-edge physical evidence on this board.
    #[must_use]
    pub fn debug_md_rank(&self, master: u8) -> u8 {
        super::application_rank(master, self.machine().reverse_rank())
    }

    /// Live storage selects for a new native MD observation pass, even when
    /// the first cycle resumes an instruction announced before attachment.
    #[must_use]
    pub fn debug_md_latches(&self) -> top_bus::observe::MdLatches {
        use super::scheduler::Devices;
        let sys = self.machine();
        sys.island.board.debug_latches(sys.chips.debug_sram_gate())
    }

    /// The native cartridge's SRAM, when fitted.
    #[must_use]
    pub fn debug_cart_sram(&self) -> Option<&[u8]> {
        self.machine().debug_cart_sram()
    }

    fn debug_sram_offset(&self, master: crate::MasterSlot, address: u32) -> Option<usize> {
        use super::{decode::Target, scheduler::Devices};
        let sys = self.machine();
        let req = top_bus::CycleReq {
            master: master as u8,
            addr: address,
            size: top_bus::Size::Byte,
            ..Default::default()
        };
        let route = sys.chips.route(sys.island.board.route(&req), &req);
        if route.target != Target::Cartridge {
            return None;
        }
        sys.chips
            .slot
            .cart
            .native()?
            .debug_sram_offset(route.address)
    }

    /// Resolve a CPU memory view to its physical RAM byte at the current cut.
    #[must_use]
    pub fn debug_ram_offset(
        &self,
        master: crate::MasterSlot,
        address: u32,
    ) -> Option<(top_bus::MdRam, u16)> {
        use super::{decode::Target, scheduler::Devices};
        let limit = match master {
            crate::MasterSlot::M68000 => 0xff_ffff,
            crate::MasterSlot::Z80 => 0xffff,
            _ => return None,
        };
        let sys = self.machine();
        let board = &sys.island.board;
        if board.pbc || address > limit {
            return None;
        }
        let req = top_bus::CycleReq {
            master: master as u8,
            addr: address,
            size: top_bus::Size::Byte,
            ..Default::default()
        };
        let route = sys.chips.route(board.route(&req), &req);
        match route.target {
            Target::WorkRam => Some((
                top_bus::MdRam::Work,
                u16::try_from(route.address & 0xffff).ok()?,
            )),
            Target::SoundRam => Some((
                top_bus::MdRam::Sound,
                u16::try_from(route.address & 0x1fff).ok()?,
            )),
            _ => None,
        }
    }

    /// One fully driven byte of a CPU's logical storage view at the current cut.
    /// Decoding uses the same bank, boot and device selects as a live request.
    #[must_use]
    pub fn debug_byte(&self, master: crate::MasterSlot, address: u32) -> Option<u8> {
        self.debug_byte_inner(master, address, false).ok()
    }

    /// One fully driven storage byte for a debugger expression at this cut.
    /// Uses the current logical mapping, including the Z80 bank.
    ///
    /// # Errors
    /// Refuses device ports, unsupported spaces and missing/partially driven bytes.
    pub fn debug_storage_byte(
        &self,
        master: crate::MasterSlot,
        address: u32,
    ) -> Result<u8, PeekError> {
        self.debug_byte_inner(master, address, true)
    }

    fn debug_byte_inner(
        &self,
        master: crate::MasterSlot,
        address: u32,
        storage_only: bool,
    ) -> Result<u8, PeekError> {
        use super::scheduler::Devices;
        let limit = match master {
            crate::MasterSlot::M68000 => 0xff_ffff,
            crate::MasterSlot::Z80 => 0xffff,
            _ => return Err(PeekError::UnsupportedSpace),
        };
        if address > limit {
            return Err(PeekError::Unmapped);
        }
        let sys = self.machine();
        let board = &sys.island.board;
        if let super::pbc::Media::Pbc(media) = &sys.chips.slot.cart {
            if master != crate::MasterSlot::Z80 {
                return Err(PeekError::UnsupportedSpace);
            }
            let req = top_bus::CycleReq {
                master: master as u8,
                addr: address,
                kind: top_bus::CycleKind::Read,
                size: top_bus::Size::Byte,
                ..Default::default()
            };
            return Ok(media.read(board.route(&req), &board.sound));
        }
        let req = top_bus::CycleReq {
            master: master as u8,
            addr: address,
            size: top_bus::Size::Byte,
            ..Default::default()
        };
        let route = sys.chips.route(board.route(&req), &req);
        sys.debug_bus_byte(route, &req, self.cut(), storage_only)
    }

    /// Atomically apply a batch of debug memory writes at the current
    /// canonical cut (A0-mut §§2–3, §4.1.2), through the state write
    /// barrier, and bump `debug_epoch` once when anything changed.
    ///
    /// The whole batch is validated and its exact before/after images
    /// computed before any storage moves; a refusal applies nothing.
    /// No-op components (post-masking equality) are dropped; an
    /// all-no-op batch returns no changes and does not bump the epoch.
    /// When the 68000 stands at `Boundary` x `Running` and a changed
    /// byte aliases its 4-byte prefetch window (through either RAM
    /// mirror), all four post-transaction window bytes are
    /// prevalidated side-effect-free first; an unreadable non-aliased
    /// byte refuses the batch with `Unavailable`. After the writes,
    /// `ir`/`ird`/`irc` are refilled from the prevalidated image.
    /// A compatible edit of an opcode whose first fetch is still outstanding
    /// reuses that fetch (§4.1.2). An incompatible opcode edit refuses the batch.
    /// Writes in one batch must not overlap the same stored byte.
    ///
    /// # Errors
    /// Returns the refusal reason; nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a range validated above is inconsistent with the
    /// storage it was validated against (an internal invariant).
    #[allow(clippy::too_many_lines)] // One atomic validation/apply pipeline.
    pub fn debug_write_memory(
        &mut self,
        writes: &[DebugMemoryWrite],
    ) -> Result<Vec<DebugMemoryChange>, DebugWriteMemoryError> {
        use alloc::collections::BTreeSet;

        use crate::MasterSlot;
        use top_bus::MdRam;
        use top_state::MemId;

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Phys {
            Work,
            Sound,
            Vram,
            Cram,
            Vsram,
            Sram,
        }
        impl Phys {
            const fn index(self) -> u8 {
                match self {
                    Self::Work => 0,
                    Self::Sound => 1,
                    Self::Vram => 2,
                    Self::Cram => 3,
                    Self::Vsram => 4,
                    Self::Sram => 5,
                }
            }
        }
        struct RawByte {
            phys: Phys,
            offset: usize,
            after: u8,
        }
        struct WordWrite {
            phys: Phys,
            index: u8,
            word: u16,
        }

        if self.state().canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let storage_byte = |sys: &Self, phys: Phys, offset: usize| -> u8 {
            let sys = &sys.machine.sys;
            match phys {
                Phys::Work => sys.island.board.work.bytes()[offset],
                Phys::Sound => sys.island.board.sound.bytes()[offset],
                Phys::Vram => sys.chips.console.vdp.debug_view().vram[offset],
                Phys::Cram => sys.chips.console.vdp.debug_view().cram[offset],
                Phys::Vsram => sys.chips.console.vdp.debug_view().vsram[offset],
                Phys::Sram => sys
                    .chips
                    .slot
                    .cart
                    .native()
                    .and_then(top_cart::Cartridge::debug_sram)
                    .map_or(0, |bytes| bytes[offset]),
            }
        };
        let mut changes: Vec<DebugMemoryChange> = Vec::new();
        let mut raw: Vec<RawByte> = Vec::new();
        let mut words: Vec<WordWrite> = Vec::new();
        let mut seen_raw: BTreeSet<(u8, usize)> = BTreeSet::new();
        let mut seen_word: BTreeSet<(u8, usize)> = BTreeSet::new();
        let extend_segment = |changes: &mut Vec<DebugMemoryChange>,
                              space: DebugMemorySpace,
                              address: u64,
                              before: u8,
                              after: u8| {
            if let Some(last) = changes.last_mut()
                && last.space == space
                && last.address + last.before.len() as u64 == address
            {
                last.before.push(before);
                last.after.push(after);
                return;
            }
            changes.push(DebugMemoryChange {
                space,
                address,
                before: alloc::vec![before],
                after: alloc::vec![after],
            });
        };

        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            // Resolve every submitted byte to (physical, offset) first;
            // CRAM/VSRAM keep their word grouping for masking below.
            let mut resolved: Vec<(Phys, usize)> = Vec::with_capacity(write.bytes.len());
            let phys_of = |space: DebugMemorySpace| -> Option<Phys> {
                Some(match space {
                    DebugMemorySpace::WorkRam => Phys::Work,
                    DebugMemorySpace::SoundRam => Phys::Sound,
                    DebugMemorySpace::Vram => Phys::Vram,
                    DebugMemorySpace::Cram => Phys::Cram,
                    DebugMemorySpace::Vsram => Phys::Vsram,
                    DebugMemorySpace::Sram => Phys::Sram,
                    DebugMemorySpace::Rom | DebugMemorySpace::M68000 | DebugMemorySpace::Z80 => {
                        return None;
                    }
                })
            };
            if let Some(phys) = phys_of(write.space) {
                let len = match phys {
                    Phys::Work | Phys::Vram => 0x1_0000,
                    Phys::Sound => 0x2000,
                    Phys::Cram => 128,
                    Phys::Vsram => 80,
                    Phys::Sram => self
                        .debug_cart_sram()
                        .ok_or(DebugWriteMemoryError::Unavailable)?
                        .len(),
                };
                let start = usize::try_from(write.address)
                    .map_err(|_| DebugWriteMemoryError::InvalidTarget)?;
                let end = start
                    .checked_add(write.bytes.len())
                    .ok_or(DebugWriteMemoryError::InvalidTarget)?;
                if end > len {
                    return Err(DebugWriteMemoryError::InvalidTarget);
                }
                resolved.extend((start..end).map(|offset| (phys, offset)));
            } else if write.space == DebugMemorySpace::Rom {
                return Err(DebugWriteMemoryError::Refused);
            } else {
                let master = if write.space == DebugMemorySpace::M68000 {
                    MasterSlot::M68000
                } else {
                    MasterSlot::Z80
                };
                let limit = if master == MasterSlot::M68000 {
                    0xff_ffffu64
                } else {
                    0xffffu64
                };
                for i in 0..write.bytes.len() as u64 {
                    let logical = write
                        .address
                        .checked_add(i)
                        .filter(|a| *a <= limit)
                        .ok_or(DebugWriteMemoryError::InvalidTarget)?;
                    let addr =
                        u32::try_from(logical).map_err(|_| DebugWriteMemoryError::InvalidTarget)?;
                    match self.debug_ram_offset(master, addr) {
                        Some((MdRam::Work, off)) => resolved.push((Phys::Work, usize::from(off))),
                        Some((MdRam::Sound, off)) => resolved.push((Phys::Sound, usize::from(off))),
                        None => {
                            // Classify by the storage signal and the
                            // board route: readable ROM/TMSS and every
                            // device port are policy refusals; an
                            // unmapped target inside the ROM image or
                            // TMSS window is still ROM space; anything
                            // else unmapped is unavailable.
                            use super::decode::Target;
                            use super::scheduler::Devices as _;
                            let sys = self.machine();
                            let req = top_bus::CycleReq {
                                master: master as u8,
                                addr,
                                size: top_bus::Size::Byte,
                                ..Default::default()
                            };
                            let route = sys.chips.route(sys.island.board.route(&req), &req);
                            let in_rom_image = self
                                .debug_cart_rom()
                                .is_some_and(|rom| (addr as usize) < rom.len());
                            return Err(match self.debug_storage_byte(master, addr) {
                                Ok(_) | Err(PeekError::DevicePort | PeekError::PartiallyDriven) => {
                                    DebugWriteMemoryError::Refused
                                }
                                Err(PeekError::Unmapped | PeekError::UnsupportedSpace) => {
                                    if route.target == Target::TmssRom || in_rom_image {
                                        DebugWriteMemoryError::Refused
                                    } else {
                                        DebugWriteMemoryError::Unavailable
                                    }
                                }
                            });
                        }
                    }
                }
            }
            match write.space {
                DebugMemorySpace::Cram | DebugMemorySpace::Vsram => {
                    let phys = phys_of(write.space).expect("word space");
                    let mask: u16 = if phys == Phys::Cram { 0x0eee } else { 0x03ff };
                    let start = resolved[0].1;
                    let last_word = (resolved[resolved.len() - 1].1) / 2;
                    for word_index in start / 2..=last_word {
                        if !seen_word.insert((phys.index(), word_index)) {
                            return Err(DebugWriteMemoryError::InvalidTarget);
                        }
                        let base = word_index * 2;
                        let before = [
                            storage_byte(self, phys, base),
                            storage_byte(self, phys, base + 1),
                        ];
                        let mut assembled = before;
                        for (i, submitted) in write.bytes.iter().enumerate() {
                            let pos = resolved[i].1;
                            if pos / 2 == word_index {
                                assembled[pos % 2] = *submitted;
                            }
                        }
                        let word = u16::from_be_bytes(assembled) & mask;
                        let after = word.to_be_bytes();
                        let palette_stale =
                            phys == Phys::Cram
                                && self.machine().chips.console.vdp.debug_palette_word(
                                    u8::try_from(word_index).expect("word index"),
                                ) != Some(word);
                        if before == after && !palette_stale {
                            continue;
                        }
                        words.push(WordWrite {
                            phys,
                            index: u8::try_from(word_index).expect("word index"),
                            word,
                        });
                        changes.push(DebugMemoryChange {
                            space: write.space,
                            address: (base) as u64,
                            before: before.to_vec(),
                            after: after.to_vec(),
                        });
                    }
                }
                _ => {
                    for (i, (phys, offset)) in resolved.into_iter().enumerate() {
                        if !seen_raw.insert((phys.index(), offset)) {
                            return Err(DebugWriteMemoryError::InvalidTarget);
                        }
                        let before = storage_byte(self, phys, offset);
                        let after = write.bytes[i];
                        if before == after {
                            continue;
                        }
                        extend_segment(
                            &mut changes,
                            write.space,
                            write.address + i as u64,
                            before,
                            after,
                        );
                        raw.push(RawByte {
                            phys,
                            offset,
                            after,
                        });
                    }
                }
            }
        }

        // Aliased-prefetch prevalidation (§4.1.2), before any write.
        let changed_byte = |master, address| {
            let (phys, offset) = match self.debug_ram_offset(master, address) {
                Some((MdRam::Work, offset)) => (Phys::Work, usize::from(offset)),
                Some((MdRam::Sound, offset)) => (Phys::Sound, usize::from(offset)),
                None => (Phys::Sram, self.debug_sram_offset(master, address)?),
            };
            raw.iter()
                .find(|byte| byte.phys == phys && byte.offset == offset)
                .map(|byte| byte.after)
        };
        if self
            .machine()
            .debug_consumed_z80_bytes()
            .any(|at| changed_byte(MasterSlot::Z80, at).is_some())
        {
            return Err(DebugWriteMemoryError::Unavailable);
        }
        let refill = self
            .machine()
            .debug_main_prefetch_edit(
                |address| changed_byte(MasterSlot::M68000, address),
                |address| self.debug_storage_byte(MasterSlot::M68000, address).ok(),
            )
            .map_err(|_| DebugWriteMemoryError::Unavailable)?;

        // Apply. Every range was validated above, so no write can fail
        // partway through the batch. Work/sound RAM goes in by whole
        // page through the synced write barrier; page images are
        // materialised before any storage moves.
        let mut materialised: Vec<(MemId, usize, Vec<u8>)> = Vec::new();
        for phys in [Phys::Work, Phys::Sound] {
            let (id, total) = match phys {
                Phys::Work => (self.machine().island.board.work.id(), 0x1_0000usize),
                _ => (self.machine().island.board.sound.id(), 0x2000usize),
            };
            let mut seen_pages: Vec<usize> = Vec::new();
            for byte in raw.iter().filter(|b| b.phys == phys) {
                let page = byte.offset / top_state::PAGE;
                if seen_pages.contains(&page) {
                    continue;
                }
                seen_pages.push(page);
                let start = page * top_state::PAGE;
                let end = (start + top_state::PAGE).min(total);
                let mut image: Vec<u8> =
                    (start..end).map(|o| storage_byte(self, phys, o)).collect();
                for other in raw.iter().filter(|b| b.phys == phys) {
                    if other.offset / top_state::PAGE == page {
                        image[other.offset - start] = other.after;
                    }
                }
                materialised.push((id, page, image));
            }
        }
        for (id, page, image) in &materialised {
            let _ = self.access(&OWNER_KEY).patch_page(*id, *page, image);
        }
        self.access(&OWNER_KEY).edit_with(
            |_| DebugWriteMemoryError::Provisional,
            |m| {
                for byte in &raw {
                    match byte.phys {
                        Phys::Vram => {
                            let _ = m
                                .chips
                                .console
                                .vdp
                                .debug_set_vram_byte(byte.offset, byte.after);
                        }
                        Phys::Sram => {
                            if let Some(cart) = m.chips.slot.cart.native_mut() {
                                let _ = cart.debug_set_sram_byte(byte.offset, byte.after);
                            }
                        }
                        Phys::Work | Phys::Sound | Phys::Cram | Phys::Vsram => {}
                    }
                }
                for word in &words {
                    match word.phys {
                        Phys::Cram => {
                            m.chips.console.vdp.debug_set_cram(word.index, word.word);
                        }
                        Phys::Vsram => {
                            let _ = m.chips.console.vdp.debug_set_vsram(word.index, word.word);
                        }
                        _ => {}
                    }
                }
                if let Some(edit) = &refill {
                    m.debug_refill_main(edit);
                }
                let edited = !changes.is_empty();
                Ok((changes, edited))
            },
        )
    }

    /// Atomically apply a batch of debugger register pokes at the current
    /// canonical cut (A0-mut §4), with `debug_epoch` bumped once when any
    /// projected register value changed. Both CPUs are validated —
    /// admissibility tables, value ranges, and (for a 68000 PC poke) the
    /// side-effect-free 4-byte prefetch window — before anything moves;
    /// a refusal applies nothing on either CPU.
    ///
    /// # Errors
    /// Returns the refusal reason; nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a range validated above is inconsistent with the
    /// storage it was validated against (an internal invariant).
    #[allow(clippy::too_many_lines)] // One atomic validate/apply pipeline.
    pub fn debug_poke_registers(
        &mut self,
        pokes: &[DebugRegisterPoke],
    ) -> Result<Vec<DebugRegisterChange>, DebugRegisterPokeError> {
        use top_m68000::DebugRegister as MReg;
        use top_z80::DebugRegister as ZReg;

        if self.state().canonical().is_err() {
            return Err(DebugRegisterPokeError::Provisional);
        }
        let mut m68k: Vec<(MReg, u64)> = Vec::new();
        let mut z80: Vec<(ZReg, u64)> = Vec::new();
        for poke in pokes {
            match poke.id {
                DebugRegisterId::M68k(reg) => {
                    let wide = match reg {
                        MReg::D(_) | MReg::A(_) | MReg::Usp | MReg::Ssp | MReg::A7 => {
                            poke.value > 0xffff_ffff
                        }
                        // SR excess bits are discarded by set_sr masking.
                        MReg::Sr | MReg::Ird | MReg::Irc | MReg::Au => false,
                        MReg::Pc => {
                            if poke.value > 0x00ff_ffff || poke.value & 1 != 0 {
                                return Err(DebugRegisterPokeError::InvalidTarget);
                            }
                            false
                        }
                    };
                    if wide {
                        return Err(DebugRegisterPokeError::InvalidTarget);
                    }
                    m68k.push((reg, poke.value));
                }
                DebugRegisterId::Z80(reg) => {
                    let wide = match reg {
                        ZReg::A | ZReg::F | ZReg::I | ZReg::R | ZReg::Im => poke.value > 0xff,
                        ZReg::Iff1 | ZReg::Iff2 => poke.value > 1,
                        ZReg::Bc
                        | ZReg::De
                        | ZReg::Hl
                        | ZReg::AfAlt
                        | ZReg::BcAlt
                        | ZReg::DeAlt
                        | ZReg::HlAlt
                        | ZReg::Ix
                        | ZReg::Iy
                        | ZReg::Sp
                        | ZReg::Pc => poke.value > 0xffff,
                        ZReg::Wz | ZReg::Q | ZReg::Ei | ZReg::P => false,
                    };
                    if wide {
                        return Err(DebugRegisterPokeError::InvalidTarget);
                    }
                    z80.push((reg, poke.value));
                }
            }
        }
        let m68k_regs: Vec<MReg> = m68k.iter().map(|(r, _)| *r).collect();
        if !m68k_regs.is_empty() {
            self.machine()
                .island
                .main
                .debug_validate_registers(&m68k_regs)
                .map_err(|e| match e {
                    top_m68000::DebugPokeError::Unavailable => DebugRegisterPokeError::Unavailable,
                    top_m68000::DebugPokeError::Refused => DebugRegisterPokeError::Refused,
                    top_m68000::DebugPokeError::InvalidTarget => {
                        DebugRegisterPokeError::InvalidTarget
                    }
                })?;
        }
        if !z80.is_empty() {
            self.machine()
                .island
                .sound
                .debug_validate_registers(&z80)
                .map_err(|e| match e {
                    top_z80::DebugPokeError::Unavailable => DebugRegisterPokeError::Unavailable,
                    top_z80::DebugPokeError::Refused => DebugRegisterPokeError::Refused,
                    top_z80::DebugPokeError::InvalidTarget => DebugRegisterPokeError::InvalidTarget,
                })?;
        }
        // 68000 PC prefetch refill (§4.1.1): read the 4-byte window
        // side-effect-free, wrapping per byte in 24 bits, before applying.
        let pc_refill = m68k
            .iter()
            .rev()
            .find(|(r, _)| *r == MReg::Pc)
            .map(|(_, v)| *v)
            .map(|pc| -> Result<(u32, u16, u16), DebugRegisterPokeError> {
                let mut image = [0u8; 4];
                for (i, byte) in image.iter_mut().enumerate() {
                    // pc + i cannot overflow: pc <= 0xff_ffff proven above.
                    let base = u32::try_from(pc).expect("pc <= 0xff_ffff");
                    let addr = (base + u32::try_from(i).expect("i < 4")) & 0x00ff_ffff;
                    *byte = self
                        .debug_storage_byte(crate::MasterSlot::M68000, addr)
                        .map_err(|_| DebugRegisterPokeError::Unavailable)?;
                }
                Ok((
                    u32::try_from(pc).expect("pc <= 0xff_ffff"),
                    u16::from_be_bytes([image[0], image[1]]),
                    u16::from_be_bytes([image[2], image[3]]),
                ))
            })
            .transpose()?;

        self.access(&OWNER_KEY).edit_with(
            |_| DebugRegisterPokeError::Provisional,
            |m| {
                let m_before = m.island.main.registers();
                let m_pc_before = u64::from(m.island.main.debug_pc() & 0x00ff_ffff);
                let z_before = m.island.sound.state().regs;

                let m_pokes: Vec<(MReg, u32)> = m68k
                    .iter()
                    .map(|(r, v)| {
                        (
                            *r,
                            u32::try_from(*v & 0xffff_ffff).expect("masked to 32 bits"),
                        )
                    })
                    .collect();
                m.island.main.debug_apply_registers(&m_pokes, pc_refill);
                m.island.sound.debug_apply_registers(&z80);

                let m_after = m.island.main.registers();
                let m_pc_after = u64::from(m.island.main.debug_pc() & 0x00ff_ffff);
                let z_after = m.island.sound.state().regs;

                let mut changes = Vec::new();
                let mut push = |id: DebugRegisterId, before: u64, after: u64| {
                    if before != after {
                        changes.push(DebugRegisterChange { id, before, after });
                    }
                };
                for i in 0..8u8 {
                    push(
                        DebugRegisterId::M68k(MReg::D(i)),
                        u64::from(m_before.d[usize::from(i)]),
                        u64::from(m_after.d[usize::from(i)]),
                    );
                }
                for i in 0..7u8 {
                    push(
                        DebugRegisterId::M68k(MReg::A(i)),
                        u64::from(m_before.a[usize::from(i)]),
                        u64::from(m_after.a[usize::from(i)]),
                    );
                }
                push(
                    DebugRegisterId::M68k(MReg::Usp),
                    u64::from(m_before.usp),
                    u64::from(m_after.usp),
                );
                push(
                    DebugRegisterId::M68k(MReg::Ssp),
                    u64::from(m_before.ssp),
                    u64::from(m_after.ssp),
                );
                push(
                    DebugRegisterId::M68k(MReg::Sr),
                    u64::from(m_before.sr),
                    u64::from(m_after.sr),
                );
                push(DebugRegisterId::M68k(MReg::Pc), m_pc_before, m_pc_after);
                let z_value = |regs: &top_z80::Registers, reg: ZReg| -> u64 {
                    match reg {
                        ZReg::A => u64::from(regs.a),
                        ZReg::F => u64::from(regs.f),
                        ZReg::Bc => u64::from(regs.bc),
                        ZReg::De => u64::from(regs.de),
                        ZReg::Hl => u64::from(regs.hl),
                        ZReg::AfAlt => u64::from(regs.af_alt),
                        ZReg::BcAlt => u64::from(regs.bc_alt),
                        ZReg::DeAlt => u64::from(regs.de_alt),
                        ZReg::HlAlt => u64::from(regs.hl_alt),
                        ZReg::Ix => u64::from(regs.ix),
                        ZReg::Iy => u64::from(regs.iy),
                        ZReg::Sp => u64::from(regs.sp),
                        ZReg::Pc => u64::from(regs.pc),
                        ZReg::I => u64::from(regs.i),
                        ZReg::R => u64::from(regs.r),
                        ZReg::Im => u64::from(regs.im),
                        ZReg::Iff1 => u64::from(regs.iff1),
                        ZReg::Iff2 => u64::from(regs.iff2),
                        ZReg::Wz | ZReg::Q | ZReg::Ei | ZReg::P => 0,
                    }
                };
                for reg in [
                    ZReg::A,
                    ZReg::F,
                    ZReg::Bc,
                    ZReg::De,
                    ZReg::Hl,
                    ZReg::AfAlt,
                    ZReg::BcAlt,
                    ZReg::DeAlt,
                    ZReg::HlAlt,
                    ZReg::Ix,
                    ZReg::Iy,
                    ZReg::Sp,
                    ZReg::Pc,
                    ZReg::I,
                    ZReg::R,
                    ZReg::Im,
                    ZReg::Iff1,
                    ZReg::Iff2,
                ] {
                    push(
                        DebugRegisterId::Z80(reg),
                        z_value(&z_before, reg),
                        z_value(&z_after, reg),
                    );
                }
                let edited = !changes.is_empty();
                Ok((changes, edited))
            },
        )
    }

    /// Sample a PBC Z80 I/O address at the current cut without a strobe.
    /// This leaves the buffered data, command phase and IRQ sources intact.
    #[must_use]
    pub fn debug_z80_port(&self, port: u16) -> Option<u8> {
        let sys = self.machine();
        if !sys.island.board.pbc {
            return None;
        }
        let req = top_bus::CycleReq {
            master: super::SOUND,
            addr: u32::from(port),
            kind: top_bus::CycleKind::IoRead,
            size: top_bus::Size::Byte,
            ..Default::default()
        };
        Some(
            sys.chips
                .console
                .peek_pbc_port(sys.island.board.route(&req).target),
        )
    }

    /// The current or pending 68000 instruction at a debugger instruction cut.
    #[must_use]
    pub fn main_debug_pc(&self) -> u32 {
        self.machine().island.main.debug_pc() & 0xff_ffff
    }

    /// Instruction at the cut, including an end announced beyond it (Q54).
    #[must_use]
    pub fn debug_location(&self, master: crate::MasterSlot) -> Option<u32> {
        let owed = self.receipts().instruction_end_announced(master as u8);
        self.machine().debug_md_pc(master, owed)
    }

    /// Run an armed, exclusive interval using session-owned recovery and
    /// equality-check storage. Publish the retained video and audio once.
    pub fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<MdMachine>,
        at_ceiling: &mut Slot<MdMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if target.domain != DomainId::Md || target.edge < from.edge {
            return RunOutcome::InvalidTarget;
        }
        if !exec.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| recovery.check(self.state()))
            .and_then(|()| at_ceiling.check(self.state()))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        exec.prepare_history(self.history_stamp(), |a, b| a == b);
        self.stage_output();
        let palette = video.wants_palette();
        self.access(&OWNER_KEY).with_auxiliary(|m| {
            if let Some(output) = &mut m.chips.av.output {
                output.capture_palette(palette);
            }
        });
        let entry = RunMark::take(exec);
        let outcome = self.run_armed(exec, target, recovery, at_ceiling, &entry);
        let outcome = match outcome {
            RunOutcome::AuditError(_) | RunOutcome::StateError(_) => {
                entry.restore(exec);
                let mut access = self.access(&OWNER_KEY);
                let _ = access.begin_pass();
                match access.restore_recovery(recovery) {
                    Ok(()) => outcome,
                    Err(error) => RunOutcome::StateError(error),
                }
            }
            _ => outcome,
        };
        self.publish_output(&outcome, video, audio);
        outcome
    }

    fn run_armed<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<MdMachine>,
        at_ceiling: &mut Slot<MdMachine>,
        entry: &RunMark<O::Mark>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let from = self.cut().edge;
        let receipts = self.receipts();
        let mut announced = receipts.match_through(exec, target);
        let ceiling = exec
            .future
            .iter()
            .chain(&announced)
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        let mut discovery = self.probe_pass(exec, from, ceiling, Pass::Armed, &receipts);
        if let Some(error) = discovery.audit_error {
            return RunOutcome::AuditError(error);
        }
        let cut = Time::md(discovery.cut);
        let mut ties = Vec::new();
        if discovery.provisional {
            take_ties(&mut discovery.hits, cut.edge, &mut ties);
            entry.restore(exec);
            if let Err(error) = self.access(&OWNER_KEY).restore_recovery(recovery) {
                return RunOutcome::StateError(error);
            }
            let retained = self.probe_pass(exec, from, cut.edge, Pass::Retain, &receipts);
            if let Some(error) = retained.audit_error {
                return RunOutcome::AuditError(error);
            }
            discovery.hits = retained.hits;
            discovery.receipts = retained.receipts;
            discovery.check_equality = retained.check_equality;
        }

        self.access(&OWNER_KEY).begin_pass().commit(cut);
        if discovery.check_equality && cut.edge != u64::MAX {
            if let Err(error) = self.save(at_ceiling) {
                return RunOutcome::StateError(error);
            }
            let mark = RunMark::take(exec);
            let output = self
                .access(&OWNER_KEY)
                .with_auxiliary(|m| m.replace_output(None));
            // The tie pass starts from the interrupts of the retained prefix.
            let mut ahead = self.receipts();
            let accepted = ahead.accept(&discovery.receipts, cut);
            debug_assert!(accepted, "one reference domain");
            let mut instant = self.probe_pass(exec, cut.edge, cut.edge + 1, Pass::Ties, &ahead);
            mark.restore(exec);
            if let Err(error) = self.access(&OWNER_KEY).restore_recovery(at_ceiling) {
                return RunOutcome::StateError(error);
            }
            self.access(&OWNER_KEY)
                .with_auxiliary(|m| m.replace_output(output));
            if let Some(error) = instant.audit_error {
                return RunOutcome::AuditError(error);
            }
            take_ties(&mut instant.hits, cut.edge, &mut ties);
            if let Some(fault) = instant.fault.filter(|fault| fault.at == cut) {
                discovery.fault = Some(fault);
            }
        }

        // A future boundary is matched anew when another command can
        // reach it. This also handles a rule armed after its commit.
        discovery.hits.retain(|hit| match hit.site {
            StopSite::Probe(ProbeEvent::InsnEnd { .. }) | StopSite::HandlerEntry { .. } => {
                hit.cut.edge <= cut.edge
            }
            _ => true,
        });
        let activity = if ties
            .iter()
            .chain(&discovery.hits)
            .chain(&exec.future)
            .any(|hit| needs_activity(hit, cut))
        {
            match self.edge_activity(from, cut, recovery, at_ceiling) {
                Ok(activity) => Some(activity),
                Err(error) => return RunOutcome::StateError(error),
            }
        } else {
            None
        };
        exec.future.append(&mut discovery.hits);
        take_ties(&mut exec.future, cut.edge, &mut ties);
        take_ties(&mut announced, cut.edge, &mut ties);
        exec.accept_history(self.history_stamp(), cut.edge != from);
        let accepted = self.access(&OWNER_KEY).accept_receipts(&discovery.receipts);
        debug_assert!(accepted, "a pass of this machine at its published cut");
        let stops = self.sort_stops(ties, cut, activity.as_ref());
        if let Some(fault) = discovery.fault.filter(|fault| fault.at == cut) {
            RunOutcome::DeviceStopped {
                cut,
                errors: alloc::vec![(fault.source, fault.error)],
                stops,
            }
        } else if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }

    fn sort_stops<R>(
        &self,
        ties: Vec<Hit<Matches<R>>>,
        cut: Time,
        activity: Option<&[crate::MasterActivity; 2]>,
    ) -> Vec<StopRequest<R>> {
        let mut stops = flatten(ties, |hit| {
            let SourceId::Master(id) = hit.source else {
                return None;
            };
            if needs_activity(hit, cut) {
                activity?.get(usize::from(id)).cloned()
            } else {
                None
            }
        });
        stops.sort_by_key(|stop| {
            let source = match stop.source {
                SourceId::Master(id) => (0, u16::from(Md::master_rank(self.machine(), id))),
                SourceId::Device(id) => (1, id),
                SourceId::Stage(id) => (2, id),
                SourceId::Host => (3, 0),
            };
            (
                source,
                stop.at.edge,
                site_order(stop.site),
                stop.occurrence,
                stop.rule_id,
            )
        });
        stops.dedup_by(|a, b| {
            (a.source, a.at, a.site, a.occurrence, a.rule_id)
                == (b.source, b.at, b.site, b.occurrence, b.rule_id)
        });
        stops
    }

    fn probe_pass<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        from: u64,
        target: u64,
        pass: Pass,
        receipts: &Receipts,
    ) -> PassResult<R>
    where
        O: Observer<Reason = Matches<R>>,
    {
        if O::RULE_EVENTS
            && exec.table == crate::TableKind::Fast
            && exec.steps == core::num::NonZeroU32::MAX
        {
            return self.probe_pass_policy(
                &mut crate::exec::FastInspect(exec),
                from,
                target,
                pass,
                receipts,
            );
        }
        self.probe_pass_policy(exec, from, target, pass, receipts)
    }

    fn probe_pass_policy<X: crate::Exec, R>(
        &mut self,
        exec: &mut X,
        from: u64,
        target: u64,
        pass: Pass,
        receipts: &Receipts,
    ) -> PassResult<R>
    where
        X::Obs: Observer<Reason = Matches<R>>,
    {
        let table = Md::table(exec.table_kind());
        let mut run = Execution::new_reference(exec, Time::md(target), table)
            .with_observer_matches(from, pass, receipts);
        if X::Obs::RULE_EVENTS
            && matches!(pass, Pass::Armed | Pass::Retain)
            && let Some(observer) = run.exec.observer()
        {
            announce_handlers(receipts, from, observer);
        }
        Md::run(
            self.access(&OWNER_KEY).begin_pass().machine_mut(),
            &mut run,
            from,
        );
        let original = run.stop_at;
        let mut cut = original;
        if X::Obs::RULE_EVENTS && matches!(pass, Pass::Armed | Pass::Retain) {
            let hits = &mut run.requests;
            cut = run
                .exec
                .observer()
                .expect("rule observer")
                .md_finish(
                    Time::md(from),
                    Time::md(original),
                    |source, at, occurrence, kind, reason| {
                        hits.push(Hit {
                            site: StopSite::Observed { kind },
                            source: match source {
                                top_bus::observe::SOURCE_M68000 => SourceId::Master(0),
                                top_bus::observe::SOURCE_Z80 => SourceId::Master(1),
                                device => SourceId::Device(device),
                            },
                            at,
                            occurrence,
                            cut: Time::md(at.edge + 1),
                            reason,
                            pending: false,
                        });
                    },
                )
                .edge;
        }
        let report = run.finish();
        PassResult {
            cut,
            fault: report.device_stop,
            provisional: cut < original
                || report.device_stop.is_some()
                || report.through.is_some_and(|edge| edge >= cut),
            check_equality: report.frontier_at_target,
            hits: report.hits,
            receipts: report.receipts,
            audit_error: report.audit_error,
        }
    }
}

/// Hand the handler entries announced at or after `from` to an armed pass.
/// A pass matches them again without executing the commit that announced them.
pub(crate) fn announce_handlers(receipts: &Receipts, from: u64, observer: &impl Observer) {
    for fact in receipts
        .announcements()
        .filter(|receipt| receipt.at().edge >= from)
        .filter_map(Receipt::handler_fact)
    {
        observer.md_announced_handler(&fact);
    }
}

fn needs_activity<R>(hit: &Hit<R>, cut: Time) -> bool {
    hit.cut.edge == cut.edge
        && hit.at.edge.checked_add(1) == Some(cut.edge)
        && matches!(hit.source, SourceId::Master(0 | 1))
        && !matches!(hit.site, StopSite::Observed { .. })
}

#[cfg(test)]
#[path = "../../tests/support/debugger.rs"]
mod tests;
