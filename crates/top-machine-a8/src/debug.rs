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
//! `Context::interrupt` reports an NMI as `Nmi` and any `/IRQ` as `Pokey`. The
//! PIA shares that line and the board does not say which chip pulled it.

use top_6502::{Direction, Proposal};
use top_a8::mmu::{Io, Region};
use top_antic::Beam;
use top_bus::{
    CycleBacking, Observer, ProbeEvent,
    a5200::{BIOS_BACKING, Context, Interrupt, Position, RAM_BACKING, ROM_BACKING},
};
use top_core::{Exec, Execution};
use top_pia::Side;

use crate::{
    Machine,
    machine::{SLOT_TICKS, previous},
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
    /// A write reaches only the storage that accepts it.
    pub write: bool,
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

    /// A DRAM byte, whatever PORTB maps over it.
    #[must_use]
    pub fn ram_byte(&self, offset: usize) -> Option<u8> {
        self.board.ram().get(offset)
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
            access_role: None,
            backing: address
                .and_then(|address| self.backing(address))
                .filter(|backing| !facts.write || backing.space == RAM),
        };
        run.probe_contextual(event, None, |observer, resumed, waived| {
            Observer::a5200_probe(observer, event, &context, resumed, waived)
        });
    }

    pub(crate) fn probe_request<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        event: &ProbeEvent,
        slot: (u64, Beam),
        request: Proposal,
    ) {
        let facts = Facts {
            write: matches!(request.direction, Direction::Write(_)),
            ..Facts::default()
        };
        self.probe(run, event, slot, Some(request.pin_address), facts);
    }
}
