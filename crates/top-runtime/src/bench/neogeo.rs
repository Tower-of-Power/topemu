// SPDX-License-Identifier: MPL-2.0
//! Linked Neo Geo cabinets on a headless bench (ADR-0040 §2.7, I-NG-LINK2
//! #1065).
//!
//! The cable belongs to the cartridges. Riding Hero and League Bowling carry a
//! communications microcontroller, and an ordinary stereo lead joins the
//! microcontrollers of two to four of them on one serial bus (S-NG-MVS quirks
//! 21 to 24, `top_neogeo::comm`). Four MVS cabinets or two AES consoles can be
//! chained (quirk 23).
//!
//! Boot each machine as usual, wrap it in a [`NeoGeoLinkSeat`] and call
//! `Bench::power_on_with` with one [`neogeo_link_cable`]. The machines must be of
//! one kind, all MVS or all AES: a bench component has one clock (ADR-0040 T5).
//! Every MVS cabinet needs its own number on DIP switches 4 and 5. The bench has
//! no display and no sound device.

use std::{collections::VecDeque, mem, num::NonZeroU64};

use top_core::{
    System,
    neogeo::{Board, LinkedNeoGeo, NeoGeo, comm},
};
use top_host_api::{
    DevicePath, EventError, HostEvent, HostEventKind, Ratio, ResetKind, StateError, Time,
    controls::admit_path,
};
use top_session::neogeo_pad_bits;
use top_workbench::{
    Cable, CableEnd, ConnectorName, Fitting, Levels, LinkEnd, Seat, SeatClock, SeatFault,
    SeatIdentity, SeatImage, SeatIndex, SeatSink, TurnBound, TurnOutcome,
};

/// The link jacks of the cartridge. Both are on the one bus.
pub const NEOGEO_LINK: ConnectorName = ConnectorName(*b"neo-link");

/// E cycles of a turn, 8.2 ms: shorter than a field.
const SLICE_CYCLES: u64 = 8_192;

/// Ticks of one E cycle of the microcontroller: 1 µs on an MVS, 0.993 µs on an
/// AES. The cable carries a level in that time, a sixteenth of a bit.
const fn cycle(board: Board) -> NonZeroU64 {
    NonZeroU64::new(board.grid().master() * comm::MASTER_PER_CYCLE).unwrap()
}

const fn slice(board: Board) -> NonZeroU64 {
    NonZeroU64::new(cycle(board).get() * SLICE_CYCLES).unwrap()
}

const _: () = {
    assert!(slice(Board::Mvs).get() < Board::Mvs.grid().field());
    assert!(slice(Board::Aes).get() < Board::Aes.grid().field());
};

fn rate(board: Board) -> Ratio {
    Ratio {
        numerator: board.grid().ticks_per_second(),
        denominator: NonZeroU64::MIN,
    }
}

/// Chain two to four MVS cabinets or two AES consoles at power-on. The bench
/// refuses another number.
#[must_use]
pub fn neogeo_link_cable(board: Board, seats: &[SeatIndex]) -> Fitting {
    Fitting {
        cable: Box::new(Bus {
            board,
            ends: seats.len(),
            low: 0,
        }),
        ends: seats
            .iter()
            .map(|&seat| CableEnd::Seat {
                seat,
                connector: NEOGEO_LINK,
            })
            .collect(),
    }
}

/// One wire. It is low while any cartridge drives it low.
struct Bus {
    board: Board,
    ends: usize,
    /// The ends that drive low.
    low: u8,
}

impl Bus {
    /// Whether an end finds the others high. A cartridge hears its own bytes
    /// without the cable.
    fn others_high(&self, end: u8) -> bool {
        self.low & !(1 << end) == 0
    }
}

impl Cable for Bus {
    fn kind(&self) -> [u8; 8] {
        *b"neo-link"
    }

    fn revision(&self) -> u32 {
        1
    }

    fn latency(&self) -> NonZeroU64 {
        cycle(self.board)
    }

    fn slice(&self) -> NonZeroU64 {
        slice(self.board)
    }

    fn accepts(&self, clocks: &[SeatClock]) -> bool {
        let most = match self.board {
            Board::Aes => 2,
            Board::Mvs => comm::MEMBERS,
        };
        (2..=most).contains(&self.ends)
            && clocks.len() == self.ends
            && clocks.iter().all(|clock| {
                clock.domain() == self.board.domain() && clock.rate() == rate(self.board)
            })
    }

    fn deadline(&self) -> Option<u64> {
        None
    }

    fn settle(&mut self, _: u64, driven: &[(u8, u64)], out: &mut Levels) {
        let before = Self { ..*self };
        for &(end, level) in driven {
            self.low &= !(1 << end);
            if level == 0 {
                self.low |= 1 << end;
            }
        }
        for end in (0_u8..).take(self.ends) {
            let high = self.others_high(end);
            if high != before.others_high(end) {
                out.push((end, u64::from(high)));
            }
        }
    }

    fn save(&self) -> Vec<u8> {
        vec![self.low]
    }

    fn restore(&mut self, state: &[u8]) -> Result<(), StateError> {
        match state {
            &[low] if usize::from(low) < 1 << self.ends => {
                self.low = low;
                Ok(())
            }
            _ => Err(StateError::Invalid),
        }
    }
}

#[derive(Default)]
struct Connector {
    arrivals: VecDeque<(Time, u64)>,
    drives: Vec<(Time, u64)>,
}

impl LinkEnd for Connector {
    fn deliver(&mut self, at: Time, value: u64) {
        self.arrivals.push_back((at, value));
    }

    fn take_drives(&mut self, out: &mut Vec<(Time, u64)>) {
        out.append(&mut self.drives);
    }
}

/// One Neo Geo with a Riding Hero or League Bowling cartridge on a link cable.
/// Only exclusive tick bounds (`TurnBound::Until`) apply.
pub struct NeoGeoLinkSeat {
    machine: LinkedNeoGeo,
    connector: Connector,
    rate: Ratio,
    identity: SeatIdentity,
}

impl NeoGeoLinkSeat {
    /// Wrap a machine that has not run yet.
    ///
    /// # Errors
    /// Refuses a machine that has run, and one without exactly one cartridge of the
    /// two titles. Thrash Rally carries another microcontroller, whose program
    /// is not known (U-2429).
    pub fn new(system: System<NeoGeo>) -> Result<Self, EventError> {
        let machine = LinkedNeoGeo::new(system).map_err(|_| EventError::Refused)?;
        let rate = Ratio {
            numerator: machine.timebase().ticks_per_second(),
            denominator: NonZeroU64::MIN,
        };
        let identity = SeatIdentity {
            system: "neogeo".into(),
            media: machine.media_digest(),
            options: machine.options_digest(),
            law: machine.fingerprint(),
        };
        Ok(Self {
            machine,
            connector: Connector::default(),
            rate,
            identity,
        })
    }

    /// Passive access to the machine and its microcontroller.
    #[must_use]
    pub const fn machine(&self) -> &LinkedNeoGeo {
        &self.machine
    }

    fn run_to(&mut self, target: Time) -> Result<(), SeatFault> {
        let from = self.cut();
        if target.domain != from.domain || target.edge < from.edge {
            return Err(SeatFault::BadCut);
        }
        while self.cut() != target {
            let cut = self.cut();
            let mut next = target;
            if let Some(&(at, value)) = self.connector.arrivals.front() {
                if at.domain != cut.domain || at.edge < cut.edge || value > 1 {
                    return Err(SeatFault::Contract);
                }
                if at == cut {
                    self.machine.receive(value != 0);
                    self.connector.arrivals.pop_front();
                    continue;
                }
                next.edge = next.edge.min(at.edge);
            }
            self.machine
                .advance(next, &mut self.connector.drives)
                .map_err(|error| match error {
                    top_core::StateError::InvalidScalar => SeatFault::BadCut,
                    error => SeatFault::Reported(format!("{error:?}")),
                })?;
        }
        Ok(())
    }
}

impl Seat for NeoGeoLinkSeat {
    fn rate(&self) -> Ratio {
        self.rate
    }

    fn cut(&self) -> Time {
        self.machine.cut()
    }

    fn identity(&self) -> SeatIdentity {
        self.identity.clone()
    }

    fn digest(&mut self) -> Result<u64, StateError> {
        self.machine.digest().map_err(|_| StateError::Invalid)
    }

    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        let event = match events {
            [] => return Ok(()),
            [event] => event,
            _ => return Err(EventError::Unsupported),
        };
        admit_path(self.cut(), event.at, DevicePath::port(0))?;
        match event.kind {
            HostEventKind::Pad { port, buttons } if port < 2 => {
                let (pressed, start_select) = neogeo_pad_bits(buttons);
                self.machine
                    .set_pad(u8::from(port == 1), pressed, start_select)
                    .map_err(|_| EventError::Refused)
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                self.machine.reset().map_err(|_| EventError::Refused)?;
                // Levels alternate, so a first change to high that the cable did
                // not take means that it still sees the wire low. If the
                // reset releases nothing by itself, say it again.
                let drives = mem::take(&mut self.connector).drives;
                let low = drives.first().is_some_and(|&(_, level)| level != 0);
                if low && self.machine.comm().level() {
                    self.connector.drives.push((self.cut(), 1));
                }
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn turn(&mut self, bound: TurnBound, _: &mut dyn SeatSink) -> TurnOutcome {
        let TurnBound::Until(target) = bound else {
            return TurnOutcome::Failed(SeatFault::Contract);
        };
        match self.run_to(target) {
            Ok(()) => TurnOutcome::Reached,
            Err(fault) => TurnOutcome::Failed(fault),
        }
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        self.machine
            .checkpoint()
            .map(SeatImage)
            .map_err(|_| StateError::Invalid)
    }

    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        self.machine
            .restore(&image.0)
            .map_err(|error| match error {
                top_core::StateError::Identity | top_core::StateError::Layout => {
                    StateError::Incompatible
                }
                _ => StateError::Invalid,
            })?;
        self.connector = Connector::default();
        Ok(())
    }

    fn link_end(&mut self, connector: ConnectorName) -> Option<&mut dyn LinkEnd> {
        (connector == NEOGEO_LINK).then_some(&mut self.connector as &mut dyn LinkEnd)
    }
}
