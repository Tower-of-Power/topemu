// SPDX-License-Identifier: MPL-2.0
//! Host players to seats (ADR-0040 §2.6).

use alloc::{vec, vec::Vec};

use top_host_api::{HostEvent, HostEventKind};

use crate::SeatIndex;

/// Rebinding of one pad. Entry `n` holds the buttons that host button `n`
/// presses, so a button may be moved, dropped or doubled. Bits follow
/// [`HostEventKind::Pad`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PadMap(pub [u16; 16]);

impl PadMap {
    pub const IDENTITY: Self = {
        let mut map = [0; 16];
        let mut bit = 0;
        while bit < 16 {
            map[bit] = 1 << bit;
            bit += 1;
        }
        Self(map)
    };

    #[must_use]
    pub fn apply(&self, buttons: u16) -> u16 {
        self.0
            .iter()
            .enumerate()
            .filter(|&(bit, _)| buttons >> bit & 1 != 0)
            .fold(0, |pressed, (_, target)| pressed | target)
    }
}

/// Where the pad of one host player goes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Route {
    /// One port of one seat.
    Seat { seat: SeatIndex, port: u8 },
    /// The same pad on several ports. An empty list disconnects the player.
    Mirror { seats: Vec<(SeatIndex, u8)> },
    /// One port of one seat, with its buttons rebound.
    Mapped {
        seat: SeatIndex,
        port: u8,
        map: PadMap,
    },
}

impl Route {
    pub const DISCONNECTED: Self = Self::Mirror { seats: Vec::new() };

    pub(crate) fn targets(&self) -> Vec<(SeatIndex, u8)> {
        match self {
            Self::Seat { seat, port } | Self::Mapped { seat, port, .. } => vec![(*seat, *port)],
            Self::Mirror { seats } => seats.clone(),
        }
    }

    fn map(&self) -> &PadMap {
        match self {
            Self::Mapped { map, .. } => map,
            Self::Seat { .. } | Self::Mirror { .. } => &PadMap::IDENTITY,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouteError {
    /// The route names a seat that is not on the bench.
    NoSuchSeat(SeatIndex),
    /// Two routes, or one route twice, drive the same port.
    Contested(SeatIndex, u8),
}

/// The routes of the bench, indexed by host player.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InputRouter {
    routes: Vec<Route>,
}

impl InputRouter {
    #[must_use]
    pub const fn new(routes: Vec<Route>) -> Self {
        Self { routes }
    }

    #[must_use]
    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// Replace the route of one player and disconnect the players a longer
    /// list needs in between.
    pub(crate) fn set(&mut self, player: u8, route: Route) {
        let player = usize::from(player);
        if self.routes.len() <= player {
            self.routes.resize(player + 1, Route::DISCONNECTED);
        }
        self.routes[player] = route;
    }

    pub(crate) fn targets(&self) -> Vec<(SeatIndex, u8)> {
        self.routes.iter().flat_map(Route::targets).collect()
    }

    /// # Errors
    /// Refuses a port with two sources and a route to a seat for which
    /// `present` is false.
    pub(crate) fn check(&self, present: impl Fn(SeatIndex) -> bool) -> Result<(), RouteError> {
        let targets = self.targets();
        for (index, &(seat, port)) in targets.iter().enumerate() {
            if !present(seat) {
                return Err(RouteError::NoSuchSeat(seat));
            }
            if targets[..index].contains(&(seat, port)) {
                return Err(RouteError::Contested(seat, port));
            }
        }
        Ok(())
    }

    /// Every port of `seat` with the player who drives it and how that player's
    /// buttons are rebound. A host whose seats read the controls through their
    /// own layouts routes with this and sends direct events.
    pub fn sources(&self, seat: SeatIndex) -> impl Iterator<Item = (usize, u8, &PadMap)> {
        self.routes
            .iter()
            .enumerate()
            .flat_map(move |(player, route)| {
                route
                    .targets()
                    .into_iter()
                    .filter(move |&(target, _)| target == seat)
                    .map(move |(_, port)| (player, port, route.map()))
            })
    }

    /// The whole pad state of every routed port of `seat`, in player order.
    /// A player absent from `pads` sends nothing.
    #[must_use]
    pub fn events_for(&self, seat: SeatIndex, pads: &[u16]) -> Vec<HostEvent> {
        let mut events = Vec::new();
        for (route, &buttons) in self.routes.iter().zip(pads) {
            let buttons = route.map().apply(buttons);
            for (target, port) in route.targets() {
                if target == seat {
                    events.push(pad(port, buttons));
                }
            }
        }
        events
    }
}

pub(crate) fn pad(port: u8, buttons: u16) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Pad {
            port: u32::from(port),
            buttons,
        },
    }
}
