// SPDX-License-Identifier: MPL-2.0
//! Read-only inspection of the XEGS board and the operands of its SALLY probes.
//!
//! The board shares SALLY and ANTIC with the Atari 5200, so its probes carry
//! the same operand record (`top_bus::a5200::Context`). What differs is the
//! storage behind an address. PORTB and the cartridge choose it, and
//! `Context::backing` names it on every probe, instruction starts included:
//!
//! | Tag | Storage | Offset | Bank |
//! | --- | --- | --- | --- |
//! | [`CARTRIDGE`] | Cartridge ROM, `$8000–BFFF` | In the mounted image | Selected bank |
//! | [`OS`] | OS ROM, including the self-test window | In the 16 KiB image | 0 |
//! | [`RAM`] | DRAM | Bus address | 0 |
//! | [`BASIC`] | BASIC ROM | In the 8 KiB image | 0 |
//! | [`GAME`] | Built-in game ROM | In the 8 KiB image | 0 |
//!
//! There is no backing for a hardware page, for a cartridge that drives no
//! single byte of its ROM, or for a write that ROM ignores.
//!
//! The board also sends ANTIC's slot owners, DMA reads, NMI edges and chip
//! writes as `top_bus::a5200::Event`s, positioned like the probes.
//!
//! `Context::interrupt` reports an NMI as `Nmi` and any `/IRQ` as `Pokey`. The
//! PIA shares that line and the board does not say which chip pulled it.

extern crate alloc;

use alloc::vec::Vec;

pub use top_6502::DebugRegister;
use top_6502::{AccessKind, DebugPokeError, Direction, Proposal};
use top_a8::mmu::{Io, Region};
use top_antic::{Beam, DmaKind, MemoryLayout};
use top_audio::a5200::Mixer;
use top_bus::{
    CycleBacking, Observer, ProbeEvent,
    a5200::{
        AccessRole, BIOS_BACKING, Chip, Context, Detail, Event, IgnoredWrite, Interrupt, Owner,
        Position, RAM_BACKING, ROM_BACKING,
    },
};
use top_cart::a8::Slot;
use top_core::{Exec, Execution, System};
use top_pia::Side;
use top_time::Time;

use crate::{
    A8, Machine,
    machine::{SLOT_TICKS, previous},
    run::owner::KEY,
    state::SlotPhase,
};

pub const CARTRIDGE: u8 = ROM_BACKING;
pub const OS: u8 = BIOS_BACKING;
pub const RAM: u8 = RAM_BACKING;
pub const BASIC: u8 = 3;
pub const GAME: u8 = 4;

/// What a probe reports besides its event.
#[derive(Clone, Copy, Default)]
pub(crate) struct Facts {
    pub interrupt: Option<Interrupt>,
    pub returning: bool,
    pub transfer: Option<(AccessRole, Option<CycleBacking>)>,
    pub ignored_write: Option<IgnoredWrite>,
}

/// One PIA port, read without acknowledging its interrupt flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PiaPort {
    /// The byte SALLY would read at the port address.
    pub read: u8,
    pub output: u8,
    pub direction: u8,
    pub control: u8,
    pub irq: bool,
}

impl Machine {
    /// The select SALLY and ANTIC share at an address.
    #[must_use]
    pub fn region(&self, address: u16) -> Region {
        self.board.decode(address)
    }

    /// ANTIC's character and player/missile areas, for an inspector.
    #[must_use]
    pub fn antic_memory_layout(&self) -> MemoryLayout {
        self.antic.debug_memory_layout()
    }

    /// The GTIA, for an inspector.
    #[must_use]
    pub const fn gtia(&self) -> &top_gtia::Gtia {
        &self.gtia
    }

    /// The POKEY, for an inspector.
    #[must_use]
    pub const fn pokey(&self) -> &top_pokey::Pokey {
        &self.pokey
    }

    /// The board mixer, to seed a second one for host playback.
    #[must_use]
    pub const fn mixer(&self) -> Mixer {
        self.output.audio
    }

    /// All DRAM, whatever PORTB maps over it.
    #[must_use]
    pub fn ram(&self) -> &[u8] {
        self.board.ram().bytes()
    }

    /// The ROM behind a probe backing space, mapped or not. `None` when the
    /// machine has no such ROM.
    #[must_use]
    pub fn rom(&self, space: u8) -> Option<&[u8]> {
        let images = self.board.rom_images();
        match space {
            OS => images.os.as_deref(),
            BASIC => images.basic.as_deref(),
            GAME => images.game.as_deref(),
            CARTRIDGE => match self.board.primary() {
                Slot::Mounted(cart) => Some(cart.rom()),
                Slot::Empty => None,
            },
            _ => None,
        }
    }

    /// PORTB as the memory mapper senses it.
    #[must_use]
    pub const fn mapping_levels(&self) -> u8 {
        self.board.state().portb()
    }

    /// Port A, then port B.
    #[must_use]
    pub fn pia_ports(&self, at: u64) -> [PiaPort; 2] {
        [(Side::A, 0xd300), (Side::B, 0xd301)].map(|(side, address)| {
            let pia = self.board.pia();
            let drive = pia.port(side);
            PiaPort {
                read: self.peek(at, address).value,
                output: drive.value,
                direction: drive.mask,
                control: self.peek(at, address + 2).value,
                irq: pia.irq(side),
            }
        })
    }

    /// The storage mapped at a CPU address.
    #[must_use]
    pub fn backing(&self, address: u16) -> Option<CycleBacking> {
        let (space, offset, bank) = match self.board.decode(address) {
            Region::Ram(offset) => (RAM, u32::try_from(offset).ok()?, 0),
            Region::Os(offset) | Region::SelfTest(offset) => (OS, u32::from(offset), 0),
            Region::Basic(offset) => (BASIC, u32::from(offset), 0),
            Region::Game(offset) => (GAME, u32::from(offset), 0),
            Region::Cartridge(_) => {
                let window = self.board.primary().window(address)?;
                (CARTRIDGE, window.offset, u16::from(window.bank))
            }
            Region::Io(_) => return None,
        };
        Some(CycleBacking {
            space,
            offset,
            bank,
        })
    }

    /// The beam slot that contains an exclusive cut.
    #[must_use]
    pub fn position_at(&self, cut: u64) -> Position {
        let next = self.bus.next_half;
        let beam = self.antic.beam();
        self.position(if cut < next - next % SLOT_TICKS {
            previous(beam, self.profile().video())
        } else {
            beam
        })
    }

    /// Whether a WSYNC write still holds SALLY.
    #[must_use]
    pub const fn waits_for_wsync(&self) -> bool {
        self.antic.waiting_for_wsync()
    }

    /// Whether SALLY stands between two instructions.
    #[must_use]
    pub fn between_instructions(&self) -> bool {
        self.cpu.debug_between_instructions()
    }

    fn position(&self, beam: Beam) -> Position {
        // At the frame cut the counter has already moved to the next field.
        let ahead = self.antic.beam().frame_cut() && !beam.frame_cut();
        Position {
            frame: self.output.fields.wrapping_sub(u64::from(ahead)),
            scanline: beam.line,
            cycle: beam.cycle,
        }
    }

    /// Deliver a SALLY probe with the operands of a rule. `address` is the one
    /// the probe names, when it names one.
    pub(crate) fn probe<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        event: &ProbeEvent,
        (at, beam): (u64, Beam),
        address: Option<u16>,
        facts: Facts,
    ) {
        let r = self.cpu.registers();
        let context = Context {
            position: self.position(beam),
            registers: [
                r.pc,
                r.a.into(),
                r.x.into(),
                r.y.into(),
                r.s.into(),
                r.p.into(),
            ],
            peek: |address| {
                if self.board.decode(address) == Region::Io(Io::Antic(0x0b)) {
                    self.antic.vcount_at(beam)
                } else {
                    self.peek(at, address).value
                }
            },
            interrupt: facts.interrupt,
            returning: facts.returning,
            window: None,
            access_role: facts.transfer.map(|(role, _)| role),
            backing: facts.transfer.map_or_else(
                || address.and_then(|address| self.backing(address)),
                |(_, backing)| backing,
            ),
            ignored_write: facts.ignored_write,
        };
        run.probe_contextual(event, None, |observer, resumed, waived| {
            Observer::a5200_probe(observer, event, &context, resumed, waived)
        });
    }

    pub(crate) fn observe_event<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        detail: Detail,
    ) {
        run.observe(|observer| {
            Observer::a5200_event(
                observer,
                Event {
                    at: Time::md(at),
                    position: self.position(beam),
                    detail,
                },
            );
        });
    }

    /// Who has the bus in the open slot.
    pub(crate) fn slot_owner(&self) -> Owner {
        match self.bus.phase {
            SlotPhase::Granted => Owner::Cpu,
            SlotPhase::Rdy => Owner::Wsync,
            SlotPhase::Reset | SlotPhase::Closed => Owner::Idle,
            SlotPhase::Dma => dma_owner(self.antic.transfer_dma()),
        }
    }

    /// The write-only record of a chip register, for the DMA map.
    pub(crate) const fn chip_register(selected: Region) -> Option<(Chip, u8)> {
        match selected {
            Region::Io(Io::Gtia(register)) => Some((Chip::Gtia, register)),
            Region::Io(Io::Pokey(register)) => Some((Chip::Pokey, register)),
            Region::Io(Io::Antic(register)) => Some((Chip::Antic, register)),
            _ => None,
        }
    }

    /// Classify the select used for the write, before any pin publication.
    pub(crate) const fn ignored_write(&self, selected: Region) -> Option<IgnoredWrite> {
        match selected {
            Region::Os(_) | Region::SelfTest(_) | Region::Basic(_) | Region::Game(_) => {
                Some(IgnoredWrite::ReadOnly)
            }
            Region::Cartridge(top_cart::a8::Select::Control)
                if matches!(self.board.primary(), Slot::Empty) =>
            {
                Some(IgnoredWrite::EmptyCartridgeSlot)
            }
            _ => None,
        }
    }

    pub(crate) fn nmi_pending(&self) -> bool {
        self.cpu.debug_nmi_pending()
    }

    pub(crate) fn request_backing(&self, request: Proposal) -> Option<CycleBacking> {
        self.backing(request.pin_address).filter(|backing| {
            !matches!(request.direction, Direction::Write(_)) || backing.space == RAM
        })
    }

    pub(crate) fn probe_request<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        event: &ProbeEvent,
        slot: (u64, Beam),
        request: Proposal,
        backing: Option<CycleBacking>,
        ignored_write: Option<IgnoredWrite>,
    ) {
        let role = match request.kind {
            AccessKind::Opcode => AccessRole::Opcode,
            AccessKind::Operand => AccessRole::Operand,
            AccessKind::DataRead | AccessKind::DataWrite => AccessRole::Data,
            AccessKind::DummyRead | AccessKind::DummyWrite | AccessKind::DiscardedOpcode => {
                AccessRole::Dummy
            }
            AccessKind::StackPush => AccessRole::StackPush,
            AccessKind::StackPull => AccessRole::StackPull,
            AccessKind::Vector => AccessRole::Vector,
        };
        let facts = Facts {
            transfer: Some((role, backing)),
            ignored_write,
            ..Facts::default()
        };
        self.probe(run, event, slot, Some(request.pin_address), facts);
    }
}

pub(crate) const fn dma_owner(kind: DmaKind) -> Owner {
    match kind {
        DmaKind::Refresh => Owner::Refresh,
        DmaKind::DisplayList => Owner::DisplayList,
        DmaKind::Lms => Owner::Lms,
        DmaKind::CharacterName => Owner::CharacterName,
        DmaKind::CharacterData => Owner::CharacterData,
        DmaKind::CharacterNameAndData => Owner::CharacterNameAndData,
        DmaKind::Playfield => Owner::Playfield,
        DmaKind::PlayerMissile => Owner::PlayerMissile,
    }
}

/// Rejection before a debugger edit changes the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MutationError {
    Provisional,
    InvalidTarget,
    Unavailable,
}

impl From<DebugPokeError> for MutationError {
    fn from(error: DebugPokeError) -> Self {
        match error {
            DebugPokeError::InvalidTarget => Self::InvalidTarget,
            DebugPokeError::Unavailable => Self::Unavailable,
        }
    }
}

/// Debugger edits of physical storage. None of them issues a bus strobe.
pub trait A8DebugExt {
    /// Write DRAM ranges as one edit. Reports whether a byte changed.
    ///
    /// # Errors
    /// Refuses a provisional cut and ranges that overlap, are out of order or
    /// leave DRAM. Nothing changes on error.
    fn a8_debug_write(&mut self, writes: &[(usize, Vec<u8>)]) -> Result<bool, MutationError>;

    /// Poke SALLY's registers as one edit. Returns the old and new value of
    /// each register that changed.
    ///
    /// # Errors
    /// `Unavailable` away from an instruction boundary, and `InvalidTarget` for
    /// a value wider than its register. Nothing changes on error.
    fn a8_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<(DebugRegister, u16, u16)>, MutationError>;
}

impl A8DebugExt for System<A8> {
    fn a8_debug_write(&mut self, writes: &[(usize, Vec<u8>)]) -> Result<bool, MutationError> {
        self.access(&KEY).edit_with(
            |_| MutationError::Provisional,
            |machine| {
                let ram = machine.board.ram_mut();
                let mut previous_end = 0;
                for (start, bytes) in writes {
                    if *start < previous_end {
                        return Err(MutationError::InvalidTarget);
                    }
                    previous_end = start
                        .checked_add(bytes.len())
                        .filter(|&end| end <= ram.len())
                        .ok_or(MutationError::InvalidTarget)?;
                }
                let mut changed = false;
                for (start, bytes) in writes {
                    if ram.bytes()[*start..*start + bytes.len()] != bytes[..] {
                        let stored = ram.write(*start, bytes);
                        debug_assert!(stored);
                        changed = true;
                    }
                }
                Ok((changed, changed))
            },
        )
    }

    fn a8_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<(DebugRegister, u16, u16)>, MutationError> {
        self.access(&KEY).edit_with(
            |_| MutationError::Provisional,
            |machine| {
                let cpu = &mut machine.cpu;
                if !cpu.debug_between_instructions() {
                    return Err(MutationError::Unavailable);
                }
                let mut plan: Vec<(DebugRegister, u16, u16)> = Vec::new();
                for &(register, value) in pokes {
                    let after = register.masked(value)?;
                    if let Some(entry) = plan.iter_mut().find(|(id, _, _)| *id == register) {
                        entry.2 = after;
                    } else {
                        plan.push((register, cpu.debug_register(register), after));
                    }
                }
                plan.retain(|(_, before, after)| before != after);
                for &(register, _, after) in &plan {
                    cpu.debug_poke(register, u32::from(after))?;
                }
                let changed = !plan.is_empty();
                Ok((plan, changed))
            },
        )
    }
}
