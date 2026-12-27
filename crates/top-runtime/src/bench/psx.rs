// SPDX-License-Identifier: MPL-2.0
//! Two Sony `PlayStation` consoles on a headless SIO1 serial link bench
//! (ADR-0040 §2.7, `SCPH-1040` link cable).
//!
//! Start each console with `Psx::power_on` (on a model with a physical serial
//! port, PU-7 through PU-23), wrap it in a [`PsxLinkSeat`], and call
//! `Bench::power_on_with` with one [`psx_link_cable`]. Both consoles must run
//! on the same video standard (NTSC or PAL) so their system clock tick grids
//! match (ADR-0040 T5). This headless instrument exposes each machine at every
//! bench cut without a display, audio device, movie, or disk writes; the bench
//! owns all pin transitions in flight.

use std::{collections::VecDeque, num::NonZeroU64};

use top_core::{
    System,
    psx::{
        LINK_SLICE_CLOCKS, LinkedPsx, Machine, Psx, PsxTimebase, PsxTimingProfile, SerialPins,
        VideoStandard, button, serial_link,
    },
};
use top_host_api::{
    DevicePath, EventError, HostEvent, HostEventKind, Ratio, ResetKind, StateError, Time,
    controls::admit_path,
};
use top_session::psx::{CONSOLE_CONTROLS, PAD_CONTROLS};
use top_workbench::{
    Cable, CableEnd, ConnectorName, Fitting, Levels, LinkEnd, Seat, SeatClock, SeatFault,
    SeatIdentity, SeatImage, SeatIndex, SeatSink, TurnBound, TurnOutcome,
};

/// The rear SIO1 serial connector (`TXD`/`RXD`, `RTS`/`CTS`, `DTR`/`DSR`).
pub const PSX_SIO1: ConnectorName = ConnectorName(*b"psx-sio1");

const NTSC_TIME: PsxTimebase = PsxTimebase::new(PsxTimingProfile::Ntsc);
const PAL_TIME: PsxTimebase = PsxTimebase::new(PsxTimingProfile::Pal);

const NTSC_LATENCY: NonZeroU64 =
    NonZeroU64::new(serial_link::LATENCY_CLOCKS * NTSC_TIME.system_clock()).unwrap();
const PAL_LATENCY: NonZeroU64 =
    NonZeroU64::new(serial_link::LATENCY_CLOCKS * PAL_TIME.system_clock()).unwrap();

const NTSC_SLICE: NonZeroU64 =
    NonZeroU64::new(LINK_SLICE_CLOCKS * NTSC_TIME.system_clock()).unwrap();
const PAL_SLICE: NonZeroU64 = NonZeroU64::new(LINK_SLICE_CLOCKS * PAL_TIME.system_clock()).unwrap();

const fn timebase_for(standard: VideoStandard) -> PsxTimebase {
    match standard {
        VideoStandard::Ntsc => NTSC_TIME,
        VideoStandard::Pal => PAL_TIME,
    }
}

const fn rate_for(time: PsxTimebase) -> Ratio {
    Ratio {
        numerator: time.ticks_per_second(),
        denominator: NonZeroU64::MIN,
    }
}

/// Fit one `SCPH-1040` serial link cable between two [`PsxLinkSeat`]s at
/// power-on for consoles sharing `standard` (NTSC or PAL).
#[must_use]
pub fn psx_link_cable(standard: VideoStandard, seats: [SeatIndex; 2]) -> Fitting {
    Fitting {
        cable: Box::new(LinkCable { standard }),
        ends: seats
            .map(|seat| CableEnd::Seat {
                seat,
                connector: PSX_SIO1,
            })
            .into(),
    }
}

struct LinkCable {
    standard: VideoStandard,
}

impl Cable for LinkCable {
    fn kind(&self) -> [u8; 8] {
        *b"psx-link"
    }

    fn revision(&self) -> u32 {
        1
    }

    fn latency(&self) -> NonZeroU64 {
        match self.standard {
            VideoStandard::Ntsc => NTSC_LATENCY,
            VideoStandard::Pal => PAL_LATENCY,
        }
    }

    fn slice(&self) -> NonZeroU64 {
        match self.standard {
            VideoStandard::Ntsc => NTSC_SLICE,
            VideoStandard::Pal => PAL_SLICE,
        }
    }

    fn accepts(&self, clocks: &[SeatClock]) -> bool {
        let expected = rate_for(timebase_for(self.standard));
        clocks.len() == 2
            && clocks.iter().all(|clock| {
                clock.domain() == PsxTimebase::REFERENCE_DOMAIN && clock.rate() == expected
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

/// Action bits of [`PAD_CONTROLS`] mapped to [`button`] masks.
const PAD_BUTTONS: [(u8, u16); 14] = [
    (4, button::UP),
    (5, button::DOWN),
    (6, button::LEFT),
    (7, button::RIGHT),
    (9, button::TRIANGLE),
    (8, button::CIRCLE),
    (0, button::CROSS),
    (1, button::SQUARE),
    (10, button::L1),
    (11, button::R1),
    (12, button::L2),
    (13, button::R2),
    (2, button::SELECT),
    (3, button::START),
];

fn pad_buttons(actions: u32) -> u16 {
    PAD_BUTTONS
        .iter()
        .filter(|(bit, _)| actions & (1 << bit) != 0)
        .fold(0, |word, (_, mask)| word | mask)
}

/// One `PlayStation` console on an `SCPH-1040` serial link cable. Only exclusive
/// tick bounds (`TurnBound::Until`) apply.
pub struct PsxLinkSeat {
    console: LinkedPsx,
    connector: Connector,
    rate: Ratio,
    identity: SeatIdentity,
}

impl PsxLinkSeat {
    /// Wrap a freshly powered-on `PlayStation` console for serial link bench use.
    ///
    /// # Errors
    /// Refuses a console that has already run, is provisional, or has no
    /// physical serial port (such as PM-41 / `PSone`).
    pub fn new(system: System<Psx>) -> Result<Self, EventError> {
        let console = LinkedPsx::new(system).map_err(|_| EventError::Refused)?;
        let rate = rate_for(console.timebase());
        let identity = SeatIdentity {
            system: "psx".into(),
            media: console.media_digest(),
            options: console.options_digest(),
            law: console.machine().identity().fingerprint,
        };
        Ok(Self {
            console,
            connector: Connector::default(),
            rate,
            identity,
        })
    }

    /// Passive access to the console, including SIO1 transceiver state and RAM.
    #[must_use]
    pub const fn machine(&self) -> &Machine {
        self.console.machine()
    }

    fn run_to(&mut self, target: Time) -> Result<(), SeatFault> {
        let time = self.console.timebase();
        if time
            .reference_bounds(time.profile(), self.cut(), target)
            .is_none()
        {
            return Err(SeatFault::BadCut);
        }
        while self.cut() != target {
            let cut = self.cut();
            let mut next = target;
            if let Some(&(at, value)) = self.connector.arrivals.front() {
                if time.reference_bounds(time.profile(), cut, at).is_none() {
                    return Err(SeatFault::Contract);
                }
                let Some(pins) = SerialPins::decode(value) else {
                    return Err(SeatFault::Contract);
                };
                if at == cut {
                    self.console
                        .receive(pins)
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
}

impl Seat for PsxLinkSeat {
    fn rate(&self) -> Ratio {
        self.rate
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
        match &event.kind {
            HostEventKind::Device { input, .. }
                if path == DevicePath::port(0) || path == DevicePath::port(1) =>
            {
                PAD_CONTROLS.check(input)?;
                let port = usize::from(path == DevicePath::port(1));
                self.console
                    .set_buttons(port, pad_buttons(input.actions))
                    .map_err(|_| EventError::Refused)
            }
            HostEventKind::Device { input, .. } if path == DevicePath::CONSOLE => {
                CONSOLE_CONTROLS.check(input)?;
                let down = input.actions & 1 != 0;
                self.console
                    .set_reset_button(down)
                    .map_err(|_| EventError::Refused)
            }
            HostEventKind::Reset(ResetKind::Soft) => {
                self.console.reset().map_err(|_| EventError::Refused)?;
                self.connector = Connector::default();
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn release_port(&mut self, port: u8) -> Result<(), EventError> {
        if port > 1 {
            return Err(EventError::Unsupported);
        }
        self.console
            .set_buttons(usize::from(port), 0)
            .map_err(|_| EventError::Refused)
    }

    fn release_console(&mut self) -> Result<(), EventError> {
        self.console
            .set_reset_button(false)
            .map_err(|_| EventError::Refused)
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
        (connector == PSX_SIO1).then_some(&mut self.connector as &mut dyn LinkEnd)
    }
}
