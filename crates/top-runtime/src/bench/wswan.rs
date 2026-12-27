// SPDX-License-Identifier: MPL-2.0
//! The two-console `WonderSwan` link on the bench (ADR-0040 §2.7).
//! The family owns the wire protocol. Each session owns its UART countdown
//! and the bench owns all frames in transit at a cut. As for an uncabled
//! session, route the two key groups and Sound as direct device events.

use std::{collections::VecDeque, num::NonZeroU64};

use sha2::{Digest, Sha256};
use top_core::wswan::{FIELD_TICKS, link};
use top_host_api::{
    CoreSession, DeviceInput, DevicePath, EventError, HostEvent, HostEventKind, Ratio,
    StateContext, StateError, StateSource, Time, VideoOut,
};
use top_session::WswanSession;
use top_time::DomainId;
use top_workbench::{
    Cable, CableEnd, ConnectorName, Fitting, Levels, LinkEnd, Seat, SeatClock, SeatFault,
    SeatIdentity, SeatImage, SeatIndex, SeatSink, TurnBound, TurnOutcome,
};

/// The console's external serial port.
pub const WSWAN_UART: ConnectorName = ConnectorName(*b"ws-uart\0");

fn rate() -> Ratio {
    Ratio {
        numerator: WswanSession::ticks_per_second().get(),
        denominator: NonZeroU64::MIN,
    }
}

/// Fit one cable between two [`WswanLinkSeat`]s at bench power-on.
#[must_use]
pub fn wswan_link_cable(seats: [SeatIndex; 2]) -> Fitting {
    Fitting {
        cable: Box::new(LinkCable),
        ends: seats
            .map(|seat| CableEnd::Seat {
                seat,
                connector: WSWAN_UART,
            })
            .into(),
    }
}

struct LinkCable;

impl Cable for LinkCable {
    fn kind(&self) -> [u8; 8] {
        *b"ws-link\0"
    }

    fn revision(&self) -> u32 {
        1
    }

    fn latency(&self) -> NonZeroU64 {
        const { NonZeroU64::new(link::LATENCY).unwrap() }
    }

    fn slice(&self) -> NonZeroU64 {
        const { NonZeroU64::new(FIELD_TICKS).unwrap() }
    }

    fn accepts(&self, clocks: &[SeatClock]) -> bool {
        clocks.len() == 2
            && clocks
                .iter()
                .all(|clock| clock.domain() == DomainId::Ngp && clock.rate() == rate())
    }

    fn deadline(&self) -> Option<u64> {
        None
    }

    fn settle(&mut self, _: u64, driven: &[(u8, u64)], out: &mut Levels) {
        out.extend(link::cross(driven));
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

/// One console on a link cable. The only legal run bound is an exclusive
/// tick on the console's grid. The seat has no movie manifest.
pub struct WswanLinkSeat {
    session: WswanSession,
    connector: Connector,
    identity: SeatIdentity,
}

impl WswanLinkSeat {
    /// # Errors
    /// The bench fits cables at power-on only. Restore an existing pair
    /// through the bench after fitting the cable.
    pub fn new(session: WswanSession) -> Result<Self, EventError> {
        if session.cut().edge != 0 {
            return Err(EventError::Refused);
        }
        let (media, law) = session.link_identity();
        let mut options = Sha256::new();
        options.update(law);
        for (key, value) in session.integrity().options {
            options.update(key.as_bytes());
            options.update([0]);
            options.update(value.as_bytes());
            options.update([0]);
        }
        let identity = SeatIdentity {
            system: "wswan".into(),
            media: Sha256::digest(media.as_flattened()).into(),
            options: options.finalize().into(),
            law,
        };
        Ok(Self {
            session,
            connector: Connector::default(),
            identity,
        })
    }

    #[must_use]
    pub const fn session(&self) -> &WswanSession {
        &self.session
    }

    fn run_to(&mut self, target: Time, out: &mut dyn SeatSink) -> Result<(), SeatFault> {
        let start = self.cut();
        if target.domain != start.domain || target.edge < start.edge {
            return Err(SeatFault::BadCut);
        }
        while self.cut().edge < target.edge {
            let cut = self.cut();
            let mut next = target;
            if let Some(&(at, value)) = self.connector.arrivals.front() {
                if at.domain != cut.domain || at.edge < cut.edge {
                    return Err(SeatFault::Contract);
                }
                if at == cut {
                    self.session
                        .receive_link(value)
                        .map_err(|_| SeatFault::Contract)?;
                    self.connector.arrivals.pop_front();
                    continue;
                }
                next.edge = next.edge.min(at.edge);
            }
            let picture = self
                .session
                .advance_link(next, out.outputs().audio, &mut self.connector.drives)
                .map_err(|error| SeatFault::Reported(format!("{error:?}")))?;
            if picture {
                out.video(VideoOut::Software(self.session.retained_picture()));
            }
        }
        Ok(())
    }

    fn release(&mut self, path: DevicePath) -> Result<(), EventError> {
        self.session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Device {
                path,
                input: DeviceInput::default(),
            },
        })
    }
}

impl Seat for WswanLinkSeat {
    fn rate(&self) -> Ratio {
        rate()
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn identity(&self) -> SeatIdentity {
        self.identity.clone()
    }

    fn digest(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn admit(&mut self, events: &[HostEvent]) -> Result<(), EventError> {
        // The bench admits one event at a time. Refuse a batch atomically.
        let event = match events {
            [] => return Ok(()),
            [event] => event,
            _ => return Err(EventError::Unsupported),
        };
        let event = event.clone();
        let reset = matches!(event.kind, HostEventKind::Reset(_));
        self.session.push_event(event)?;
        if reset {
            self.connector = Connector::default();
        }
        Ok(())
    }

    fn release_port(&mut self, port: u8) -> Result<(), EventError> {
        self.release(DevicePath::port(u32::from(port)))
    }

    fn release_console(&mut self) -> Result<(), EventError> {
        self.release(DevicePath::CONSOLE)
    }

    fn turn(&mut self, bound: TurnBound, out: &mut dyn SeatSink) -> TurnOutcome {
        let TurnBound::Until(target) = bound else {
            return TurnOutcome::Failed(SeatFault::Contract);
        };
        match self.run_to(target, out) {
            Ok(()) => TurnOutcome::Reached,
            Err(fault) => TurnOutcome::Failed(fault),
        }
    }

    fn checkpoint(&mut self) -> Result<SeatImage, StateError> {
        crate::session::save_file(&mut self.session).map(SeatImage)
    }

    fn restore(&mut self, image: &SeatImage) -> Result<(), StateError> {
        self.session
            .load_state(StateContext::SameInstance, StateSource::Bytes(&image.0))?;
        self.connector = Connector::default();
        Ok(())
    }

    fn link_end(&mut self, connector: ConnectorName) -> Option<&mut dyn LinkEnd> {
        (connector == WSWAN_UART).then_some(&mut self.connector as &mut dyn LinkEnd)
    }
}
