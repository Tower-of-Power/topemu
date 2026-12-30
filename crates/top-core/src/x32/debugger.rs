// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_bus::av::{AudioSink, FrameSink};
use top_bus::{Observer, ProbeEvent, SourceId};
use top_state::{MemId, PAGE, Slot, Stateful};
use top_time::{DomainId, Time};

use crate::exec::{
    Execution, Hit, Pass, ReceiptUpdate, Receipts, RunMark, flatten, site_order, take_ties,
};
use crate::md::MdPass;
use crate::{
    Composition, DebugWriteMemoryError, Inspect, Rewind, RuleMatch, RunOutcome, StopRequest,
    StopSite, System,
};

type Profile<const L: bool, const GRID: bool, const PEER: bool> = super::S32xProfile<L, GRID, PEER>;

type Matches<R> = Vec<RuleMatch<R>>;

/// ADR-0012 lets either SH finish a private turn beyond the public cut. Keep
/// the registers before each such phase and every retirement still due to the
/// debugger. The machine itself must keep the natural turn, including SDRAM
/// ordering, across stops. Only the armed debugger retains this history.
#[derive(Default)]
pub(super) struct PeerLead {
    pub(super) registers: [Vec<(u64, crate::Sh2Registers)>; 2],
    pub(super) ends: Vec<(u8, u64, u64)>,
}

impl PeerLead {
    fn advance(&mut self, cut: u64, next: Self) {
        for (phases, more) in self.registers.iter_mut().zip(next.registers) {
            phases.retain(|&(at, _)| at >= cut);
            phases.extend(more);
        }
        self.ends.retain(|&(_, _, end)| end > cut);
        self.ends.extend(next.ends);
    }

    // A single forward receipt per master cannot represent all the instructions
    // in the lead. Match them against the current step without tracing twice.
    fn match_ends<O, R>(
        &self,
        exec: &mut Inspect<O>,
        from: u64,
        target: Time,
        entry: &RunMark<O::Mark>,
        hits: &mut Vec<Hit<Matches<R>>>,
    ) where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        if O::ENABLED && !self.ends.is_empty() {
            for &(master, at, end) in &self.ends {
                if end <= from || end > target.edge {
                    continue;
                }
                let boundary = crate::exec::Boundary::with_time(master, Time::md(at), None, None);
                if let top_bus::Flow::Stop(reason) = exec.obs.probe(&boundary.event(), false)
                    && !reason.is_empty()
                {
                    let mut hit = boundary.hit(reason);
                    hit.cut = Time::md(end);
                    hits.push(hit);
                }
            }
            entry.restore(exec);
        }
    }
}

struct PassResult<R> {
    cut: u64,
    hits: Vec<Hit<Matches<R>>>,
    receipts: ReceiptUpdate,
    fault: Option<crate::DeviceStop>,
    provisional: bool,
    check_equality: bool,
    audit_error: Option<crate::AuditError>,
}

pub use super::dreq::DreqView;
pub use super::map::{AdapterView, EncoderView};
pub use super::pwm::PwmView;
pub use super::video::VdpView;

#[derive(Default)]
struct Publication {
    md: Option<crate::MdOutput>,
    audio: Vec<(u64, Vec<[i16; 2]>)>,
}
impl AudioSink for Publication {
    fn push(&mut self, pcm: top_bus::av::PcmBatch<'_>) {
        self.audio.push((pcm.first, pcm.frames.to_vec()));
    }
}
/// Owned side-effect-free state at the current exclusive cut.
pub struct S32xDebugView {
    pub cut: Time,
    pub main: top_m68000::Registers,
    pub sound: top_z80::Registers,
    /// Exclusive private cursors of the cooperative SH profile, in MD reference ticks.
    pub sh_private_clocks: Option<[u64; 2]>,
    pub sh: [top_sh7604::Scalars; 2],
    /// Instructions each SH-2 has retired since power-on; a load keeps them.
    pub sh_retired: [u64; 2],
    pub adapter: AdapterView,
    pub encoder: EncoderView,
    pub vdp: VdpView,
    pub pwm: PwmView,
    pub dreq: DreqView,
    pub comm: [u8; 16],
    pub sh_transactions: [top_bus::Transaction; 4],
    pub md_transaction: top_bus::Transaction,
    pub sh_transaction: top_bus::Transaction,
}
impl super::XIsland {
    pub(crate) fn debug_adapter_store<'a>(
        &'a self,
        id: top_bus::observe::StoreId,
        overlay: &'a [u8],
    ) -> Option<&'a [u8]> {
        use top_bus::observe::mars;
        match id {
            mars::SDRAM => Some(self.debug_sdram()),
            mars::PALETTE => Some(self.debug_palette()),
            mars::VECTOR => Some(overlay),
            _ => {
                let index =
                    |stores: [top_bus::observe::StoreId; 2]| stores.iter().position(|&s| s == id);
                if let Some(page) = index(mars::PAGE) {
                    return self.debug_framebuffer(page);
                }
                if let Some(chip) = index(mars::BOOT) {
                    return Some(self.pair.debug_private(chip, true));
                }
                Some(self.pair.debug_private(index(mars::ARRAY)?, false))
            }
        }
    }

    pub(crate) fn debug_sdram(&self) -> &[u8] {
        self.pair.sdram()
    }

    pub(crate) fn debug_framebuffer(&self, page: usize) -> Option<&[u8]> {
        Some(self.video.pages.get(page)?.bytes())
    }

    pub(crate) fn debug_palette(&self) -> &[u8] {
        self.video.cram.bytes()
    }

    pub(crate) fn debug_frame_queue(&self) -> [Option<super::S32xBufferedView>; 4] {
        self.video.regs.inspect().queue
    }

    /// Only backed video memory is safe to inspect. Neither window strobes
    /// registers, advances a pending fill or changes ownership of the VDP.
    pub(crate) fn debug_video_byte(&self, address: u32, sh: bool) -> Option<u8> {
        let bytes = match super::video::storage(address, sh)? {
            crate::Storage::X32DrawPage => {
                self.debug_framebuffer(usize::from(!self.video.regs.inspect().display))?
            }
            crate::Storage::X32Cram => self.debug_palette(),
            _ => return None,
        };
        bytes.get(address as usize & (bytes.len() - 1)).copied()
    }

    pub(crate) fn debug_sh_registers(&self) -> [top_sh7604::Scalars; 2] {
        self.pair.inspect()
    }

    pub(crate) fn debug_sh_symbol(
        &self,
        md: &crate::MdMachine,
        master: u8,
        address: u32,
    ) -> Option<top_bus::observe::MdCartByte> {
        use top_bus::observe::{MdCartByte as Byte, mars};
        let chip = usize::from(master.checked_sub(3)?);
        if chip >= 2 {
            return None;
        }
        let physical = address & !0x2000_0000;
        if (physical as usize) < self.pair.debug_private(chip, true).len() {
            return Some(Byte::Storage(mars::BOOT[chip], physical));
        }
        if (0x0600_0000..0x0800_0000).contains(&physical) {
            return Some(Byte::Storage(mars::SDRAM, physical & 0x3_ffff));
        }
        if super::pair::cart_offset(address, self.pair.cartridge_slot).is_some() {
            // The PRO board owns its storage. Its host placeholder is not a
            // native cartridge and never names a program byte.
            if md.pro().is_some() {
                return None;
            }
            let req = top_bus::CycleReq {
                master,
                addr: address,
                size: top_bus::Size::Byte,
                kind: top_bus::CycleKind::Read,
                ..Default::default()
            };
            return Some(md.debug_sh_origins(&req)[0]);
        }
        self.debug_video_symbol(physical, true)
    }

    /// Lanes of one aligned cartridge longword, as a single SH-2 transfer
    /// selects them. Nothing is strobed.
    pub(crate) fn debug_sh_cart(
        &self,
        md: &crate::MdMachine,
        address: u32,
    ) -> Option<[top_bus::observe::MdCartByte; 4]> {
        super::pair::cart_offset(address, self.pair.cartridge_slot)?;
        Some(md.debug_sh_origins(&top_bus::CycleReq {
            master: 3,
            addr: address & !3,
            size: top_bus::Size::Long,
            kind: top_bus::CycleKind::Read,
            ..Default::default()
        }))
    }

    // Called only after bus selection, so CD boot still takes precedence.
    pub(crate) fn debug_adapter_symbol(
        &self,
        address: u32,
    ) -> Option<top_bus::observe::MdCartByte> {
        use top_bus::observe::{MdCartByte as Byte, mars};
        match address {
            0x70..=0x73 => None, // Writable H interrupt vector latch.
            0..=0xff => Some(Byte::Storage(mars::VECTOR, address)),
            _ => self.debug_video_symbol(address, false),
        }
    }

    fn debug_video_symbol(&self, address: u32, sh: bool) -> Option<top_bus::observe::MdCartByte> {
        use top_bus::observe::{MdCartByte as Byte, mars};
        let store = match super::video::storage(address, sh)? {
            crate::Storage::X32DrawPage => {
                mars::PAGE[usize::from(!self.video.regs.inspect().display)]
            }
            crate::Storage::X32Cram => return Some(Byte::Storage(mars::PALETTE, address & 0x1ff)),
            _ => return None,
        };
        Some(Byte::Storage(store, address & 0x1_ffff))
    }

    pub(crate) fn debug_sh_storage(
        &self,
        md: &crate::MdMachine,
        at: u64,
        master: u8,
        address: u32,
    ) -> Option<u8> {
        let chip = usize::from(master.checked_sub(3)?);
        if chip >= 2 {
            return None;
        }
        if let Some(byte) = self.pair.cached_byte(chip, address) {
            return Some(byte);
        }
        if let Some(offset) = super::pair::cart_offset(address, self.pair.cartridge_slot) {
            let req = top_bus::CycleReq {
                master,
                addr: address,
                size: top_bus::Size::Byte,
                kind: top_bus::CycleKind::Read,
                ..Default::default()
            };
            return md
                .peek_sh_cart(&req, offset, at)
                .ok()
                .map(|data| data.to_le_bytes()[0]);
        }
        if let Some((page, offset, _)) = self.video.debug_draw_byte(address) {
            return page.bytes().get(offset).copied();
        }
        self.pair.storage_byte(chip, address)
    }

    /// Every stored copy of the RAM byte behind an SH-2 address: SDRAM or the
    /// drawn frame buffer page, then any line that either cache holds for it.
    fn debug_sh_copies(&self, address: u32) -> Option<Vec<(MemId, usize)>> {
        // Regions 0 and 1 are the cached and uncached views of external memory.
        if address >> 29 > 1 {
            return None;
        }
        let physical = address & 0x1fff_ffff;
        let mut copies = Vec::with_capacity(3);
        if let Some((page, offset, overwrite)) = self.video.debug_draw_byte(physical) {
            if overwrite {
                return None;
            }
            copies.push((page.id(), offset));
        } else {
            let offset = physical
                .checked_sub(super::pair::SDRAM_BASE)
                .filter(|&offset| offset < 0x0200_0000)?;
            let mut sdram = None;
            self.pair.blocks(|block| {
                // The first block is the SDRAM itself.
                sdram.get_or_insert((block.id(), block.bytes().len()));
            });
            let (id, len) = sdram?;
            copies.push((id, offset as usize & (len - 1)));
        }
        for (chip, scalars) in self.pair.inspect().iter().enumerate() {
            if let Some(way) = scalars.cache.lookup(physical) {
                self.pair.blocks(|block| {
                    if block.id().path == super::pair::CHIP_PATHS[chip] {
                        // Four ways of 1 KiB.
                        copies.push((block.id(), (way << 10) | (physical as usize & 0x3ff)));
                    }
                });
            }
        }
        Some(copies)
    }
}
impl<const LINK: bool, const GRID: bool, const PEER: bool>
    System<super::S32xProfile<LINK, GRID, PEER>>
{
    /// Live adapter windows including the vector overlay, RV and ROM bank.
    #[must_use]
    pub fn debug_symbol_byte(
        &self,
        master: u8,
        address: u32,
    ) -> Option<top_bus::observe::MdCartByte> {
        use super::{
            decode::MdSelect,
            map::{CartridgeSlot, Select},
        };
        let m = self.machine();
        let island = &m.slot.island;
        if master >= 3 {
            return island.debug_sh_symbol(&m.md, master, address);
        }
        m.md.debug_symbol_byte(
            master,
            address,
            None,
            Some((&m.slot.link.map, CartridgeSlot::Inserted)),
            |select, at| {
                if select != MdSelect::X32(Select::Adapter) {
                    return None;
                }
                island.debug_adapter_symbol(at)
            },
        )
    }

    /// Lanes of an aligned SH-2 cartridge longword, `None` outside the window.
    #[must_use]
    pub fn debug_sh_cart(&self, address: u32) -> Option<[top_bus::observe::MdCartByte; 4]> {
        let m = self.machine();
        m.slot.island.debug_sh_cart(&m.md, address)
    }

    /// Physical bytes for the cartridge CDL dictionary and frozen images.
    #[must_use]
    pub fn debug_mars_store(&self, id: top_bus::observe::StoreId) -> Option<&[u8]> {
        use top_bus::observe::mars;
        let m = self.machine();
        let x = &m.slot.island;
        match id {
            // The PRO board has its own programmable storage. Its host
            // placeholder must never be published as a native cartridge.
            mars::PROGRAM if m.md.pro().is_none() => m.md.debug_cart_rom(),
            mars::WORK => Some(self.work_ram()),
            mars::SOUND => Some(self.sound_ram()),
            mars::SRAM => m.md.debug_cart_sram(),
            _ => x.debug_adapter_store(id, m.slot.harness.overlay.as_ref()),
        }
    }

    /// Parallel save wiring for physical byte interchange.
    #[must_use]
    pub fn debug_parallel_save(&self) -> Option<top_cart::ParallelSave> {
        match self.machine().md.cartridge_board().ok()?.save {
            top_cart::Save::Parallel(save) => Some(save),
            _ => None,
        }
    }

    /// Native mapper controlling the program image, if present.
    #[must_use]
    pub fn debug_mars_mapper(&self) -> Option<top_cart::Mapper> {
        self.machine()
            .md
            .cartridge_board()
            .ok()
            .map(|board| board.mapper)
    }

    /// Same-edge order for the cartridge composition.
    #[must_use]
    pub fn debug_mars_rank(&self, master: u8) -> u8 {
        super::rank(master, self.machine().md.reverse_rank())
    }

    /// Physical Z80 storage at the current cut, independent of the bus grant.
    #[must_use]
    pub fn sound_ram(&self) -> &[u8] {
        self.machine().md.sound_ram()
    }

    #[must_use]
    pub fn inspect_32x(&self) -> S32xDebugView {
        let m = self.machine();
        S32xDebugView {
            cut: self.cut(),
            main: m.md.main_registers(),
            sound: m.md.sound_registers(),
            sh: m.slot.island.pair.inspect(),
            sh_retired: m.slot.island.pair.retired(),
            sh_private_clocks: PEER.then_some(m.slot.island.pair.turns.clocks),
            adapter: m.slot.link.map.inspect(),
            encoder: m.slot.link.map.irq.inspect(),
            vdp: m.slot.island.video.regs.inspect(),
            pwm: m.slot.island.pwm.inspect(
                m.slot
                    .link
                    .map
                    .sh_read_high
                    .filter(|_| super::pwm::Pwm::sh(m.slot.link.pair_comm_cycle.req())),
            ),
            dreq: if m.slot.island.cooperative.active {
                m.slot.island.cooperative.devices.inspect()
            } else {
                m.slot.island.fifo.inspect()
            },
            comm: m.slot.island.pair.comm.bytes,
            sh_transactions: m.slot.island.pair.debug_records(),
            md_transaction: m.slot.link.comm_cycle,
            sh_transaction: m.slot.link.pair_comm_cycle,
        }
    }
    /// Main registers, instruction location and architectural PC at the cut.
    #[must_use]
    pub fn debug_68k(&self) -> (crate::M68kRegisters, Option<u32>, u32) {
        let md = &self.machine().md;
        let owed = self.receipts().instruction_end_announced(0);
        (
            md.main_registers(),
            md.debug_md_pc(crate::MasterSlot::M68000, owed),
            md.debug_main_pc(),
        )
    }

    /// Sound registers and instruction location at the cut.
    #[must_use]
    pub fn debug_z80(&self) -> (crate::Z80Registers, Option<u32>) {
        let md = &self.machine().md;
        let owed = self.receipts().instruction_end_announced(1);
        (
            md.sound_registers(),
            md.debug_md_pc(crate::MasterSlot::Z80, owed),
        )
    }

    /// Passive storage view by core master. The serial window borrows a copy
    /// of the map so an inspection can never post a request to the live board.
    #[must_use]
    pub fn debug_cpu_byte(&self, master: u8, address: u32) -> Option<u8> {
        let slot = match master {
            0 => crate::MasterSlot::M68000,
            1 => crate::MasterSlot::Z80,
            3 | 4 => return self.debug_sh_byte(master, address),
            _ => return None,
        };
        let m = self.machine();
        let x = &m.slot.island;
        let overlay = &m.slot.harness.overlay;
        let mut map = m.slot.link.map;
        let window = x.serial_window(
            &mut map,
            overlay,
            super::cooperative::MainService::CARTRIDGE,
        );
        m.md.debug_32x_byte(slot, address, self.cut(), &window, |at| match at {
            0x70..=0x73 => Some(m.slot.link.map.read(overlay, &x.pair.comm, at)),
            0..=0xff => overlay.get(at as usize).copied(),
            _ => x.debug_video_byte(at, false),
        })
    }

    /// Architectural registers at the debugger cut, together with the actual
    /// private cursors. `inspect_32x` continues to expose the saved machine.
    #[must_use]
    pub fn debug_sh_registers(&self) -> [(crate::Sh2Registers, Option<u64>); 2] {
        let pair = &self.machine().slot.island.pair;
        core::array::from_fn(|chip| {
            let regs = pair.debug_lead.registers[chip]
                .iter()
                .find(|(at, _)| *at >= self.cut().edge)
                .map_or_else(|| pair.chip_regs(chip), |&(_, regs)| regs);
            (regs, PEER.then_some(pair.turns.clocks[chip]))
        })
    }

    fn take_peer_lead(&mut self) -> PeerLead {
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| core::mem::take(&mut m.slot.island.pair.debug_lead))
    }

    /// Copy a stable memory block, including caches, SDRAM and both pages.
    #[must_use]
    pub fn debug_memory(&self, id: top_state::MemId) -> Option<alloc::vec::Vec<u8>> {
        let mut bytes = None;
        self.machine().blocks(|b| {
            if b.id() == id {
                bytes = Some(b.bytes().to_vec());
            }
        });
        bytes
    }
    /// Side-effect-free backing storage for an SH instruction or data listing.
    #[must_use]
    pub fn debug_sh_byte(&self, master: u8, address: u32) -> Option<u8> {
        let m = self.machine();
        m.slot
            .island
            .debug_sh_storage(&m.md, self.cut().edge, master, address)
    }
    /// Store bytes in the RAM of an SH-2 address at the current cut, as a host
    /// edit outside the machine's time. Returns whether a byte changed.
    ///
    /// SDRAM and the normal image of the frame buffer page being drawn are
    /// admitted, through the cached or the uncached view. A line that either
    /// SH-2 holds for the same address is updated, so both agree with the RAM.
    /// The overwrite image, the palette, registers, cache arrays, boot ROM and
    /// cartridge are refused. Buffered frame buffer writes still land later, and
    /// an instruction already in a pipeline runs as it was fetched.
    ///
    /// # Errors
    /// Returns the refusal; nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a validated byte is outside its own storage.
    pub fn debug_write_sh(
        &mut self,
        address: u32,
        bytes: &[u8],
    ) -> Result<bool, DebugWriteMemoryError> {
        if self.state().canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let mut writes: Vec<(MemId, usize, u8)> = Vec::with_capacity(bytes.len());
        for (i, &value) in bytes.iter().enumerate() {
            let at = u32::try_from(i)
                .ok()
                .and_then(|i| address.checked_add(i))
                .ok_or(DebugWriteMemoryError::InvalidTarget)?;
            let copies = self
                .machine()
                .slot
                .island
                .debug_sh_copies(at)
                .ok_or(DebugWriteMemoryError::Refused)?;
            writes.extend(copies.into_iter().map(|(id, offset)| (id, offset, value)));
        }
        // The write barrier takes whole pages, so merge each page once.
        let mut pages: Vec<(MemId, usize)> = Vec::new();
        for &(id, offset, _) in &writes {
            if !pages.contains(&(id, offset / PAGE)) {
                pages.push((id, offset / PAGE));
            }
        }
        let mut changed = false;
        for (id, page) in pages {
            let start = page * PAGE;
            let mut image = Vec::new();
            self.machine().blocks(|block| {
                if block.id() == id {
                    let end = (start + PAGE).min(block.bytes().len());
                    image = block.bytes()[start..end].to_vec();
                }
            });
            for &(at, offset, value) in &writes {
                if at == id && offset / PAGE == page {
                    image[offset - start] = value;
                }
            }
            changed |= self
                .access(&crate::md::OWNER_KEY)
                .patch_page(id, page, &image)
                .expect("validated RAM page");
        }
        self.access(&crate::md::OWNER_KEY).edit_with(
            |_| DebugWriteMemoryError::Provisional,
            |_| Ok((changed, changed)),
        )
    }

    pub fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<super::S32xMachine<LINK, GRID, PEER>>,
        at_ceiling: &mut Slot<super::S32xMachine<LINK, GRID, PEER>>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_stoppable_video(
            exec, target, recovery, at_ceiling, video, audio, None, &mut true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_stoppable_video<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<super::S32xMachine<LINK, GRID, PEER>>,
        at_ceiling: &mut Slot<super::S32xMachine<LINK, GRID, PEER>>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        layers: Option<(&mut dyn FrameSink, &mut dyn FrameSink)>,
        complete: &mut bool,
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
        self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
            m.slot.island.video.capture = Some(alloc::boxed::Box::new(super::video::Capture::new(
                from.edge,
            )));
            m.md.begin_output(crate::MdOutput::default(), true);
        });
        let entry = RunMark::take(exec);
        let mut publication = Publication::default();
        let mut lead = self.take_peer_lead();
        let outcome = self.run_armed(
            exec,
            target,
            recovery,
            at_ceiling,
            &entry,
            &mut publication,
            &mut lead,
        );
        let outcome = match outcome {
            RunOutcome::AuditError(_) | RunOutcome::StateError(_) => {
                entry.restore(exec);
                let mut access = self.access(&crate::md::OWNER_KEY);
                let _ = access.begin_pass();
                match access.restore_recovery(recovery) {
                    Ok(()) => outcome,
                    Err(error) => RunOutcome::StateError(error),
                }
            }
            _ => outcome,
        };
        if matches!(
            outcome,
            RunOutcome::AuditError(_) | RunOutcome::StateError(_)
        ) {
            publication = Publication::default();
        }
        let md = if publication.md.is_some() {
            for (first, frames) in &publication.audio {
                audio.push(top_bus::av::PcmBatch {
                    first: *first,
                    rate: 48000,
                    frames,
                });
            }
            publication.md.take()
        } else {
            self.access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.md.publish_output(&outcome, &mut (), audio))
        };
        let end = self.cut().edge;
        let mars = self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
            m.slot.island.pair.debug_lead = lead;
            m.slot.island.video.capture_until(end);
            m.slot.island.video.capture.take()
        });
        if let Some((mars, md)) = mars.zip(md) {
            *complete &= mars.compose(md, video, layers).is_none();
        }
        outcome
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Machine recovery and retained publication are separate borrowed workspaces.
    fn run_armed<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<super::S32xMachine<LINK, GRID, PEER>>,
        at_ceiling: &mut Slot<super::S32xMachine<LINK, GRID, PEER>>,
        entry: &RunMark<O::Mark>,
        publication: &mut Publication,
        lead: &mut PeerLead,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let from = self.cut().edge;
        let receipts = self.receipts();
        let mut announced = receipts.match_through(exec, target);
        if PEER {
            lead.match_ends(exec, from, target, entry, &mut announced);
        }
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
            if let Err(error) = self
                .access(&crate::md::OWNER_KEY)
                .restore_recovery(recovery)
            {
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

        // The disposable equality and activity passes restore the machine.
        // Keep only the history produced by the retained prefix.
        let next = self.take_peer_lead();
        self.access(&crate::md::OWNER_KEY).begin_pass().commit(cut);
        if discovery.check_equality && cut.edge != u64::MAX {
            if let Err(error) = self.save(at_ceiling) {
                return RunOutcome::StateError(error);
            }
            let mark = RunMark::take(exec);
            publication.md = self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
                m.md.publish_output(&RunOutcome::<R>::Reached(cut), &mut (), publication)
            });
            let saved_mars = self
                .access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.slot.island.video.capture.take());

            // The tie pass starts from the interrupts of the retained prefix.
            let mut ahead = self.receipts();
            let accepted = ahead.accept(&discovery.receipts, cut);
            debug_assert!(accepted, "one reference domain");
            let mut instant = self.probe_pass(exec, cut.edge, cut.edge + 1, Pass::Ties, &ahead);
            mark.restore(exec);
            if let Err(error) = self
                .access(&crate::md::OWNER_KEY)
                .restore_recovery(at_ceiling)
            {
                return RunOutcome::StateError(error);
            }

            self.access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.slot.island.video.capture = saved_mars);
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
        exec.future.append(&mut discovery.hits);
        take_ties(&mut exec.future, cut.edge, &mut ties);
        take_ties(&mut announced, cut.edge, &mut ties);
        exec.accept_history(self.history_stamp(), cut.edge != from);
        let accepted = self
            .access(&crate::md::OWNER_KEY)
            .accept_receipts(&discovery.receipts);
        debug_assert!(accepted, "a pass of this machine at its published cut");
        let activity = if cut.edge > from
            && ties.iter().any(|hit| {
                hit.cut.edge == cut.edge
                    && hit.at.edge.checked_add(1) == Some(cut.edge)
                    && matches!(hit.source, SourceId::Master(_))
                    && !matches!(hit.site, StopSite::Observed { .. })
            }) {
            match self.edge_activity(from, cut, recovery, at_ceiling, publication) {
                Ok(activity) => Some(activity),
                Err(error) => return RunOutcome::StateError(error),
            }
        } else {
            None
        };
        let stops = self.sort_stops(ties, cut, activity.as_ref());
        if PEER {
            lead.advance(cut.edge, next);
        }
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
        activity: Option<&[crate::MasterActivity; 7]>,
    ) -> Vec<StopRequest<R>> {
        let mut stops = flatten(ties, |hit| {
            if hit.at.edge.checked_add(1) == Some(cut.edge)
                && !matches!(hit.site, StopSite::Observed { .. })
            {
                if let SourceId::Master(id) = hit.source {
                    return activity?.get(usize::from(id)).cloned();
                }
            }
            None
        });
        stops.sort_by_key(|stop| {
            let source = match stop.source {
                SourceId::Master(id) => (
                    0,
                    u16::from(super::S32xProfile::<LINK, GRID, PEER>::master_rank(
                        self.machine(),
                        id,
                    )),
                ),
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
        if PEER {
            return self.probe_pass_policy(
                &mut crate::exec::SingleStep(exec),
                from,
                target,
                pass,
                receipts,
            );
        }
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
        let table = super::S32xProfile::<LINK, GRID, PEER>::table(exec.table_kind());
        // Discovery cannot lower an island limit after its peer has passed it.
        // Scan disposable state, then replay to the least semantic cut.
        let scan = if pass == Pass::Armed {
            Pass::Scan
        } else {
            pass
        };
        let mut run = Execution::new_reference(exec, Time::md(target), table)
            .with_observer_matches(from, scan, receipts);
        if X::Obs::RULE_EVENTS
            && matches!(pass, Pass::Armed | Pass::Retain)
            && let Some(observer) = run.exec.observer()
        {
            crate::md::announce_handlers(receipts, from, observer);
        }
        super::S32xProfile::<LINK, GRID, PEER>::run(
            self.access(&crate::md::OWNER_KEY)
                .begin_pass()
                .machine_mut(),
            &mut run,
            from,
        );
        let original = run.stop_at;
        let mut cut = run
            .requests
            .iter()
            .map(|hit| hit.cut.edge)
            .filter(|&cut| cut <= original)
            .min()
            .unwrap_or(original);
        if X::Obs::RULE_EVENTS && matches!(pass, Pass::Armed | Pass::Retain) {
            let hits = &mut run.requests;
            cut = cut.min(
                run.exec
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
                    .edge,
            );
        }
        let report = run.finish();
        PassResult {
            cut,
            fault: report.device_stop,
            provisional: cut < original
                || report.device_stop.is_some()
                || report.through.is_some_and(|edge| edge >= cut),
            check_equality: cut == original,
            hits: report.hits,
            receipts: report.receipts,
            audit_error: report.audit_error,
        }
    }
}

pub(crate) struct DebuggerEdge<const N: usize> {
    md: [crate::MasterActivity; 2],
    masters: [crate::MasterActivity; N],
}
impl<const N: usize> Default for DebuggerEdge<N> {
    fn default() -> Self {
        Self {
            md: Default::default(),
            masters: core::array::from_fn(|_| crate::MasterActivity::default()),
        }
    }
}
impl<const N: usize> DebuggerEdge<N> {
    pub(crate) fn into_activities(mut self) -> [crate::MasterActivity; N] {
        for (activity, md) in self.masters.iter_mut().zip(self.md) {
            activity.address_registers = md.address_registers;
            activity.exception_vector = md.exception_vector;
            activity.interrupt_accepted |= md.interrupt_accepted;
        }
        self.masters
    }
}
impl<const N: usize> crate::Exec for DebuggerEdge<N> {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Self;
    const STEPPED: bool = true;
    fn observer(&mut self) -> Option<&mut Self> {
        Some(self)
    }
    fn table_kind(&self) -> crate::TableKind {
        crate::TableKind::Exact
    }
    fn steps(&self) -> core::num::NonZeroU32 {
        core::num::NonZeroU32::MIN
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
    fn activity(&mut self, master: u8) -> Option<&mut crate::MasterActivity> {
        match master {
            crate::mcd::SUB_ACTIVITY => self.masters.get_mut(usize::from(master)),
            _ => self.md.get_mut(usize::from(master)),
        }
    }
}
impl<const N: usize> Observer for DebuggerEdge<N> {
    const ENABLED: bool = true;
    const SH2_DATA: bool = true;
    type Reason = ();
    fn event(&mut self, _: u8, _: &top_bus::Event) {}
    fn apply(&mut self, _: u16, _: &top_bus::Apply) {}
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> top_bus::Flow<()> {
        match *event {
            ProbeEvent::Before {
                master, addr, kind, ..
            } => {
                self.masters[usize::from(master)].access = Some(crate::IssuedAccess {
                    address: addr,
                    kind,
                    pending: true,
                });
            }
            ProbeEvent::After {
                master, addr, kind, ..
            }
            | ProbeEvent::AfterWithStatus {
                master, addr, kind, ..
            } => {
                self.masters[usize::from(master)].access = Some(crate::IssuedAccess {
                    address: addr,
                    kind,
                    pending: false,
                });
            }
            ProbeEvent::Accept {
                master,
                kind: top_bus::InputKind::Interrupt,
                ..
            } => self.masters[usize::from(master)].interrupt_accepted = true,
            _ => (),
        }
        top_bus::Flow::Continue
    }
}
impl<const LINK: bool, const GRID: bool, const PEER: bool>
    System<super::S32xProfile<LINK, GRID, PEER>>
{
    fn edge_activity(
        &mut self,
        from: u64,
        cut: Time,
        entry: &mut Slot<super::S32xMachine<LINK, GRID, PEER>>,
        saved: &mut Slot<super::S32xMachine<LINK, GRID, PEER>>,
        publication: &mut Publication,
    ) -> Result<[crate::MasterActivity; 7], top_state::StateError> {
        self.save(saved)?;
        if publication.md.is_none() {
            publication.md = self.access(&crate::md::OWNER_KEY).with_auxiliary(|m| {
                m.md.publish_output(&RunOutcome::<()>::Reached(cut), &mut (), publication)
            });
        }
        let mars = self
            .access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.slot.island.video.capture.take());
        self.access(&crate::md::OWNER_KEY).restore_recovery(entry)?;
        let edge = cut.edge - 1;
        if from < edge {
            let mut play = crate::Play;
            let table = Profile::<LINK, GRID, PEER>::table(crate::TableKind::Fast);
            if PEER {
                let mut stepped = crate::exec::SingleStep(&mut play);
                Profile::<LINK, GRID, PEER>::run(
                    self.access(&crate::md::OWNER_KEY)
                        .begin_pass()
                        .machine_mut(),
                    &mut Execution::new(&mut stepped, edge, table),
                    from,
                );
            } else {
                Profile::<LINK, GRID, PEER>::run(
                    self.access(&crate::md::OWNER_KEY)
                        .begin_pass()
                        .machine_mut(),
                    &mut Execution::new(&mut play, edge, table),
                    from,
                );
            }
        }
        let mut activity = DebuggerEdge::<7>::default();
        // Fast cartridge ROM refuses an Exact run, but this pass only reads
        // one edge and the saved cut replaces its state below.
        Profile::<LINK, GRID, PEER>::run_admitted(
            self.access(&crate::md::OWNER_KEY)
                .begin_pass()
                .machine_mut(),
            &mut Execution::new(
                &mut activity,
                cut.edge,
                Profile::<LINK, GRID, PEER>::table(crate::TableKind::Exact),
            ),
            edge,
        );
        self.access(&crate::md::OWNER_KEY).restore_recovery(saved)?;
        self.access(&crate::md::OWNER_KEY)
            .with_auxiliary(|m| m.slot.island.video.capture = mars);
        Ok(activity.into_activities())
    }
}
