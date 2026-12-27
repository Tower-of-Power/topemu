// SPDX-License-Identifier: MPL-2.0
//! Two Game.com machines on a headless serial bench (ADR-0040 §2.7).
//!
//! Start each machine with `Gamecom::power_on` or `Gamecom::power_on_kept`,
//! wrap it in a [`GamecomLinkSeat`] and call `Bench::power_on_with` with
//! one [`gamecom_link_cable`]. Both models run on the same clock. This
//! instrument exposes the board at each cut, without a display, audio
//! device, movie or disk writes. The bench owns levels still in flight.

use std::{collections::VecDeque, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_core::{
    System,
    gamecom::{
        Gamecom, GamecomTimebase, Inputs, Key, LinkedGamecom, Machine, NOMINAL_FIELD_TICKS,
        Pointer, TICKS_PER_SECOND, serial_link,
    },
};
use top_host_api::{
    DevicePath, EventError, HostEvent, HostEventKind, Ratio, ResetKind, StateError, Time,
    controls::admit_path,
};
use top_session::gamecom::devices::CONSOLE;
use top_workbench::{
    Cable, CableEnd, ConnectorName, Fitting, Levels, LinkEnd, Seat, SeatClock, SeatFault,
    SeatIdentity, SeatImage, SeatIndex, SeatSink, TurnBound, TurnOutcome,
};

/// The dedicated `TxDB` and `RxDB` pins of the SM8521.
pub const GAMECOM_UART: ConnectorName = ConnectorName(*b"gc-uart\0");

const RATE: Ratio = Ratio {
    numerator: TICKS_PER_SECOND,
    denominator: NonZeroU64::MIN,
};

/// Fit the two crossed lines at power-on.
#[must_use]
pub fn gamecom_link_cable(seats: [SeatIndex; 2]) -> Fitting {
    Fitting {
        cable: Box::new(LinkCable),
        ends: seats
            .map(|seat| CableEnd::Seat {
                seat,
                connector: GAMECOM_UART,
            })
            .into(),
    }
}

struct LinkCable;

impl Cable for LinkCable {
    fn kind(&self) -> [u8; 8] {
        *b"gc-link\0"
    }

    fn revision(&self) -> u32 {
        1
    }

    fn latency(&self) -> NonZeroU64 {
        const { NonZeroU64::new(serial_link::LATENCY).unwrap() }
    }

    fn slice(&self) -> NonZeroU64 {
        const { NonZeroU64::new(NOMINAL_FIELD_TICKS).unwrap() }
    }

    fn accepts(&self, clocks: &[SeatClock]) -> bool {
        clocks.len() == 2
            && clocks.iter().all(|clock| {
                clock.domain() == GamecomTimebase::REFERENCE_DOMAIN && clock.rate() == RATE
            })
    }

    fn deadline(&self) -> Option<u64> {
        None
    }

    fn settle(&mut self, _: u64, driven: &[(u8, u64)], out: &mut Levels) {
        out.extend(serial_link::cross(driven));
    }

    fn save(&self) -> Vec<u8> {
        Vec::new()
    }

    fn restore(&mut self, state: &[u8]) -> Result<(), StateError> {
        state.is_empty().then_some(()).ok_or(StateError::Invalid)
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

/// One cabled Game.com or Pocket Pro. Only exclusive tick bounds apply.
pub struct GamecomLinkSeat {
    console: LinkedGamecom,
    connector: Connector,
    identity: SeatIdentity,
}

impl GamecomLinkSeat {
    /// # Errors
    /// Refuses a machine that has already run or has a driven input.
    pub fn new(system: System<Gamecom>) -> Result<Self, EventError> {
        let console = LinkedGamecom::new(system).map_err(|_| EventError::Refused)?;
        let identity = SeatIdentity {
            system: "gamecom".into(),
            media: Sha256::digest(console.media().as_flattened()).into(),
            options: Sha256::digest([console.machine().model() as u8]).into(),
            law: console.machine().identity().fingerprint,
        };
        Ok(Self {
            console,
            connector: Connector::default(),
            identity,
        })
    }

    /// Passive access to the console, including the UART flags and RAM.
    #[must_use]
    pub const fn machine(&self) -> &Machine {
        self.console.machine()
    }

    fn run_to(&mut self, target: Time) -> Result<(), SeatFault> {
        if GamecomTimebase
            .reference_bounds(self.cut(), target)
            .is_none()
        {
            return Err(SeatFault::BadCut);
        }
        while self.cut() != target {
            let cut = self.cut();
            let mut next = target;
            if let Some(&(at, value)) = self.connector.arrivals.front() {
                if GamecomTimebase.reference_bounds(cut, at).is_none() || value > 1 {
                    return Err(SeatFault::Contract);
                }
                if at == cut {
                    self.console
                        .receive(value != 0)
                        .map_err(|_| SeatFault::Contract)?;
                    self.connector.arrivals.pop_front();
                    continue;
                }
                next.edge = next.edge.min(at.edge);
            }
            self.console
                .advance(next, &mut self.connector.drives)
                .map_err(|error| SeatFault::Reported(format!("{error:?}")))?;
        }
        Ok(())
    }

    fn set_inputs(&mut self, inputs: Inputs) -> Result<(), EventError> {
        self.console
            .set_inputs(inputs)
            .map_err(|_| EventError::Refused)
    }
}

// Action bits are the console's legacy pad bits (ADR-0065). The board
// uses the matrix position instead.
fn keys(actions: u32) -> u16 {
    [
        Key::B,
        Key::D,
        Key::Menu,
        Key::Pause,
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::A,
        Key::C,
        Key::Sound,
        Key::Power,
    ]
    .into_iter()
    .enumerate()
    .filter(|(bit, _)| actions & (1 << bit) != 0)
    .fold(0, |held, (_, key)| held | key.mask())
}

impl Seat for GamecomLinkSeat {
    fn rate(&self) -> Ratio {
        RATE
    }

    fn cut(&self) -> Time {
        self.console.cut()
    }

    fn identity(&self) -> SeatIdentity {
        self.identity.clone()
    }

    fn digest(&mut self) -> Result<u64, StateError> {
        self.console.digest().map_err(|_| StateError::Invalid)
    }

    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        let event = match events {
            [] => return Ok(()),
            [event] => event,
            _ => return Err(EventError::Unsupported),
        };
        let path = match &event.kind {
            HostEventKind::Device { path, .. } => *path,
            _ => DevicePath::port(0),
        };
        admit_path(self.cut(), event.at, path)?;
        let mut held = self.machine().board().memory.inputs;
        match &event.kind {
            HostEventKind::Device { input, .. } if path == DevicePath::port(0) => {
                CONSOLE.check(input)?;
                held.keys = keys(input.actions);
            }
            HostEventKind::Pad { port: 0, buttons } => held.keys = keys(u32::from(*buttons)),
            HostEventKind::Gun {
                port: 0,
                secondary: false,
                input,
            } => {
                held.pointer = Pointer {
                    x: input.x,
                    y: input.y,
                    offscreen: input.offscreen,
                    buttons: input.buttons,
                };
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                self.console.reset().map_err(|_| EventError::Refused)?;
                self.connector = Connector::default();
                return Ok(());
            }
            _ => return Err(EventError::Unsupported),
        }
        self.set_inputs(held)
    }

    fn release_port(&mut self, port: u8) -> Result<(), EventError> {
        if port != 0 {
            return Err(EventError::Unsupported);
        }
        self.set_inputs(Inputs::NONE)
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
        self.console
            .checkpoint()
            .map(SeatImage)
            .map_err(|_| StateError::Invalid)
    }

    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        self.console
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
        (connector == GAMECOM_UART).then_some(&mut self.connector as &mut dyn LinkEnd)
    }
}
