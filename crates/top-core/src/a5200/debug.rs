// SPDX-License-Identifier: MPL-2.0
//! Immutable debugger operands and typed observation delivery for the 5200 board.

use top_6502::{Direction, Proposal};
use top_antic::{Beam, DmaKind};
use top_bus::Size;
use top_bus::a5200::{Chip, Context, Detail, Event, Interrupt, Owner, Position};
use top_time::Time;

use super::board::{Select, select};
use super::{
    A5200, Machine,
    run::{SALLY, cycle_kind},
    state::SlotPhase,
};
use crate::{Exec, ProbeEvent, System, exec::Execution};

impl System<A5200> {
    /// Raw character and player/missile storage selected by ANTIC.
    #[must_use]
    pub fn a5200_antic_memory_layout(&self) -> top_antic::MemoryLayout {
        self.machine.sys.antic.debug_memory_layout()
    }

    /// Physical ANTIC position at the exclusive cut.
    #[must_use]
    pub fn a5200_position(&self) -> Position {
        self.machine.sys.debug_position(self.a5200_beam())
    }

    /// The mapper bank and physical payload offset visible at this address.
    #[must_use]
    pub fn a5200_window(&self, address: u16) -> Option<top_cart::a5200::Window> {
        use top_cart::a5200::Introspect;
        self.machine.sys.cart.window(address)
    }

    /// The GTIA, for read-only inspection.
    #[must_use]
    pub fn a5200_gtia(&self) -> &top_gtia::Gtia {
        &self.machine.sys.gtia
    }

    /// The POKEY, for read-only inspection.
    #[must_use]
    pub fn a5200_pokey(&self) -> &top_pokey::Pokey {
        &self.machine.sys.pokey
    }

    /// The board audio coupling, which a presentation mixer starts from.
    #[must_use]
    pub fn a5200_mixer(&self) -> top_audio::a5200::Mixer {
        self.machine.sys.audio
    }

    /// Whether the next SALLY operation is an opcode fetch.
    #[must_use]
    pub fn a5200_between_instructions(&self) -> bool {
        self.machine.sys.cpu.debug_between_instructions()
    }

    /// Whether ANTIC is holding the CPU with WSYNC.
    #[must_use]
    pub fn a5200_wsync(&self) -> bool {
        self.machine.sys.antic.waiting_for_wsync()
    }
}

impl Machine {
    pub(super) const fn debug_position(&self, beam: Beam) -> Position {
        Position {
            frame: self
                .board
                .fields
                .wrapping_sub((self.antic.beam().frame_cut() && !beam.frame_cut()) as u64),
            scanline: beam.line,
            cycle: beam.cycle,
        }
    }

    pub(super) fn observe<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        detail: Detail,
    ) {
        if let Some(observer) = run.exec.observer() {
            top_bus::Observer::a5200_event(
                observer,
                Event {
                    at: Time::md(at),
                    position: self.debug_position(beam),
                    detail,
                },
            );
        }
    }

    pub(super) fn observe_colour_clock<X: Exec>(
        run: &mut Execution<'_, X>,
        beam: Beam,
        x: u8,
        signals: u32,
    ) {
        if let Some(observer) = run.exec.observer() {
            top_bus::Observer::a5200_colour_clock(observer, beam.line, x, signals);
        }
    }

    pub(super) fn observe_audio<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64) {
        if let Some(observer) = run.exec.observer() {
            top_bus::Observer::a5200_audio(
                observer,
                Time::md(at),
                self.pokey.audio().stems,
                self.audio.speaker(),
            );
        }
    }

    pub(super) fn observe_opening<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        nmi: bool,
        owner: Option<Owner>,
    ) {
        if nmi {
            let source = if beam.line == 248 {
                Interrupt::Vbi
            } else {
                Interrupt::Dli
            };
            self.observe(
                run,
                at,
                beam,
                Detail::NmiEdge {
                    source,
                    already_pending: self.cpu.debug_nmi_pending(),
                },
            );
        }
        if let Some(owner) = owner {
            self.observe(run, at, beam, Detail::Slot { owner });
        }
    }

    pub(super) fn observe_slot_owner<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
    ) {
        let owner = match self.board.phase {
            SlotPhase::Granted => Owner::Cpu,
            SlotPhase::Rdy => Owner::Wsync,
            SlotPhase::Reset | SlotPhase::Closed => Owner::Idle,
            SlotPhase::Dma => owner(self.antic.transfer_dma()),
        };
        self.observe(run, at, beam, Detail::Slot { owner });
    }

    pub(super) fn observe_cpu_effect<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        request: Proposal,
        byte: u8,
        banks: [u8; 2],
    ) {
        if !X::OBSERVED {
            return;
        }
        let address = request.pin_address;
        let detail = match request.direction {
            Direction::Read => Detail::Read {
                owner: Owner::Cpu,
                address,
                value: byte,
            },
            Direction::Write(value) => Detail::Write {
                address,
                value,
                register: register(address),
            },
        };
        self.observe(run, at, beam, detail);
        self.observe_bank(run, at, beam, address, banks);
        self.debug_probe(
            run,
            ProbeEvent::After {
                master: SALLY,
                addr: u32::from(address),
                size: Size::Byte,
                pc: None,
                data: u32::from(byte),
                kind: cycle_kind(request),
                at,
            },
            beam,
            None,
            false,
        );
    }

    pub(super) fn observe_bank<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        at: u64,
        beam: Beam,
        address: u16,
        before: [u8; 2],
    ) {
        let after = self.cart.banks();
        if before != after {
            self.observe(
                run,
                at,
                beam,
                Detail::Bank {
                    address,
                    before,
                    after,
                },
            );
        }
    }

    pub(super) fn debug_probe<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        event: ProbeEvent,
        beam: Beam,
        interrupt: Option<Interrupt>,
        returning: bool,
    ) {
        let r = self.cpu.registers();
        run.a5200_probe(
            &event,
            &Context {
                position: self.debug_position(beam),
                registers: [
                    r.pc,
                    r.a.into(),
                    r.x.into(),
                    r.y.into(),
                    r.s.into(),
                    r.p.into(),
                ],
                peek: |address| {
                    if select(address) == Select::Antic && address & 0x0f == 0x0b {
                        self.antic.vcount_at(beam)
                    } else {
                        self.bus_peek(address).unwrap_or(self.board.cpu_bus)
                    }
                },
                interrupt,
                returning,
            },
        );
    }
}

pub(super) const fn owner(kind: DmaKind) -> Owner {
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

pub(super) const fn register(address: u16) -> Option<(Chip, u8)> {
    let [low, _] = address.to_le_bytes();
    match select(address) {
        Select::Antic => Some((Chip::Antic, low & 0x0f)),
        Select::Gtia => Some((Chip::Gtia, low & 0x1f)),
        Select::Pokey => Some((Chip::Pokey, low & 0x0f)),
        _ => None,
    }
}
