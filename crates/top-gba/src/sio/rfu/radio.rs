// SPDX-License-Identifier: MPL-2.0
//! Two isolated radios on one lossless channel. See the parent specification.

use super::{Body, FRAME, Pod, Reply};

// Six transmission opportunities per 60 Hz device frame. Time is in
// reference ticks, independent of either console's STOP state.
const PERIOD: u64 = FRAME / 6;
const BEACON: u64 = 24 * PERIOD;
const SLOT_ZERO: u64 = 334 * top_time::GbaTimebase::TICKS_PER_SECOND / 1_000_000;

fn next_slot(edge: u64) -> u64 {
    edge.saturating_add(PERIOD - edge % PERIOD)
}

#[repr(u8)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Pod)]
enum Role {
    #[default]
    Idle = 0,
    Closed = 1,
    Open = 2,
    Scan = 3,
    Joining = 4,
    Client = 5,
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct Station {
    #[id(1)]
    role: Role,
    #[id(2)]
    sequence: u16,
    #[id(3)]
    id: u16,
    /// Host ID requested by a client, or the host's reserved client ID.
    #[id(4)]
    peer: u16,
    #[id(5)]
    setup: u32,
    #[id(6)]
    announcement: [u32; 6],
    #[id(7)]
    discovered: Body,
    #[id(8)]
    outgoing: Body,
    #[id(9)]
    incoming: Body,
    #[id(10)]
    beacon: Option<u64>,
    #[id(11)]
    transmit: Option<u64>,
    #[id(12)]
    response: Option<u64>,
    #[id(13)]
    pub(super) notice: u8,
}

impl Station {
    fn host(&self) -> bool {
        matches!(self.role, Role::Closed | Role::Open)
    }

    fn linked(&self, other: &Self) -> bool {
        self.id != 0 && self.peer != 0 && self.peer == other.id && other.peer == self.id
    }

    fn assign(&mut self, seat: usize) {
        self.sequence = self.sequence % 0x7fff + 1;
        self.id = self.sequence | if seat == 0 { 0 } else { 0x8000 };
    }

    pub(super) fn reset(&mut self, other: &mut Self) {
        if self.host() && self.linked(other) {
            other.disconnected();
        }
        *self = Self {
            sequence: self.sequence,
            ..Self::default()
        };
    }

    fn leave(&mut self) {
        self.role = Role::Idle;
        self.id = 0;
        self.peer = 0;
        self.incoming = Body::default();
        self.outgoing = Body::default();
        self.notice = 0;
    }

    fn disconnected(&mut self) {
        self.leave();
        self.notice = 0x29;
    }

    pub(super) fn next(&self) -> u64 {
        [self.beacon, self.transmit, self.response]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(u64::MAX)
    }

    pub(super) fn timeout(&self) -> u64 {
        u64::from(self.setup & 255) * FRAME
    }

    fn free_slot(&self) -> u32 {
        // All setup sizes include slot zero. No other slot is wired to
        // this local pair, even while a departed client holds a reservation.
        if self.role == Role::Open && self.peer == 0 {
            0
        } else {
            0xff
        }
    }

    fn advertise(&mut self, other: &mut Self, seat: usize) {
        match other.role {
            Role::Scan => {
                let mut room = Body::one(u32::from(self.id) | (self.free_slot() << 16));
                room.words[1..7].copy_from_slice(&self.announcement);
                room.len = 7;
                other.discovered = room;
            }
            Role::Joining if other.peer == self.id && self.free_slot() == 0 => {
                other.assign(seat ^ 1);
                self.peer = other.id;
            }
            _ => {}
        }
    }

    /// Stage the host packet at transmit. Both sides see the exchange
    /// complete only once slot zero has consumed the client's reply.
    pub(super) fn advance(&mut self, other: &mut Self, seat: usize, edge: u64) {
        if self.beacon == Some(edge) {
            self.beacon = Some(edge.saturating_add(BEACON));
            self.advertise(other, seat);
        }
        if self.transmit == Some(edge) {
            self.transmit = None;
            if self.linked(other) {
                // The old packet and its unread completion share one slot.
                // Replacing it withdraws both until the new reply is sampled.
                other.notice = 0;
                other.incoming = self.outgoing;
            }
            self.response = Some(edge.saturating_add(SLOT_ZERO));
        }
        if self.response == Some(edge) {
            self.response = None;
            if self.linked(other) {
                if other.outgoing.len != 0 {
                    self.incoming = core::mem::take(&mut other.outgoing);
                }
                other.notice = 0x28;
            }
            // A new send-and-wait can already own the next radio slot.
            if self.transmit.is_none() {
                self.notice = 0x28;
            }
        }
    }

    pub(super) fn valid(&self, other: &Self, seat: usize) -> bool {
        let host = self.host();
        let data =
            |packet: &Body, from_host: bool| packet.len == 0 || valid_data(packet, from_host);
        self.sequence <= 0x7fff
            && (self.id == 0
                || (self.id & 0x7fff == self.sequence && usize::from(self.id >> 15) == seat))
            && (self.setup >> 22) & 3 != 2
            && self.beacon.is_some() == (self.role == Role::Open)
            && (host || (self.transmit.is_none() && self.response.is_none()))
            && ((self.transmit.is_none() && self.response.is_none()) || self.outgoing.len > 0)
            && matches!(self.notice, 0 | 0x28 | 0x29)
            && matches!(self.discovered.len, 0 | 7)
            && data(&self.outgoing, host)
            && data(&self.incoming, !host)
            && match self.role {
                Role::Idle | Role::Scan => {
                    self.id == 0
                        && self.peer == 0
                        && self.outgoing.len == 0
                        && self.incoming.len == 0
                }
                Role::Joining if self.id == 0 => self.peer != 0,
                Role::Client | Role::Joining => other.host() && self.linked(other),
                Role::Open | Role::Closed => self.id != 0,
            }
    }

    fn status(&self, other: &Self, cmd: u8) -> Body {
        match cmd {
            0x11 => Body::one(if self.linked(other) { 0xff } else { 0 }),
            0x12 => Body::one(0x0083_0117),
            0x13 => Body::one(
                (self.role as u32) << 24
                    | (u32::from(self.role == Role::Client) << 16)
                    | u32::from(self.id),
            ),
            0x14 => self.clients(true),
            _ => {
                let mut config = Body::default();
                config.words[..6].copy_from_slice(&self.announcement);
                config.len = 6;
                if self.host() {
                    config.push(self.setup);
                }
                config.push(0x101);
                config
            }
        }
    }

    fn clients(&self, include_slot: bool) -> Body {
        let mut list = Body::default();
        if include_slot {
            list.push(self.free_slot());
        }
        if self.host() && self.peer != 0 {
            list.push(u32::from(self.peer));
        }
        list
    }

    fn discover(&mut self, cmd: u8, seat: usize, edge: u64, arg: u32) -> Reply {
        match (cmd, self.role) {
            (0x19, Role::Idle | Role::Closed) => {
                if self.peer == 0 {
                    self.assign(seat);
                }
                self.role = Role::Open;
                self.notice = 0;
                self.beacon = Some(next_slot(edge));
            }
            (0x1a | 0x1b, Role::Open) => {
                if cmd == 0x1b {
                    self.role = Role::Closed;
                    self.beacon = None;
                }
                return Ok(self.clients(false));
            }
            (0x1c, Role::Idle) => {
                self.role = Role::Scan;
                self.discovered = Body::default();
            }
            (0x1d | 0x1e, Role::Scan) => {
                let rooms = self.discovered;
                if cmd == 0x1e {
                    self.role = Role::Idle;
                    self.discovered = Body::default();
                }
                return Ok(rooms);
            }
            (0x1f, Role::Idle) => {
                self.peer = u16::try_from(arg).ok().filter(|&id| id != 0).ok_or(0_u32)?;
                self.role = Role::Joining;
                self.notice = 0;
            }
            (0x20 | 0x21, Role::Joining) => {
                if self.id == 0 {
                    if cmd == 0x20 {
                        return Ok(Body::one(0x0100_0000));
                    }
                    self.peer = 0;
                    self.role = Role::Idle;
                    return Ok(Body::one(0x01ff_0000));
                }
                if cmd == 0x21 {
                    self.role = Role::Client;
                }
                return Ok(Body::one(u32::from(self.id)));
            }
            _ => return Err(1),
        }
        Ok(Body::default())
    }

    fn send(&mut self, body: &Body, edge: u64) -> Reply {
        if !self.host() && self.role != Role::Client {
            return Err(1);
        }
        let mut packet = *body;
        // A header-only poll can repeat up to four previous bytes [2].
        if packet.len == 1 {
            packet.push(self.outgoing.words[1]);
        }
        if !valid_data(&packet, self.host()) {
            return Err(0);
        }
        let bytes = data_length(&packet, self.host());
        let last = usize::from(packet.len - 1);
        packet.words[last] &= u32::MAX >> ((4 - bytes % 4) % 4 * 8);
        self.outgoing = packet;
        if self.host() {
            self.transmit = Some(next_slot(edge));
            self.notice = 0;
        }
        Ok(Body::default())
    }

    pub(super) fn command(
        &mut self,
        other: &mut Self,
        seat: usize,
        edge: u64,
        cmd: u8,
        body: &Body,
    ) -> Reply {
        let arity = match cmd {
            0x16 => 6,
            0x17 | 0x1f | 0x30 => 1,
            0x24 | 0x25 => return self.send(body, edge),
            0x10..=0x15 | 0x19..=0x1e | 0x20 | 0x21 | 0x26 | 0x27 | 0x37 | 0x3d => 0,
            _ => return Err(2),
        };
        if body.len != arity {
            return Err(0);
        }
        let arg = body.words[0];
        match cmd {
            0x10 | 0x3d => self.reset(other),
            0x11..=0x15 => return Ok(self.status(other, cmd)),
            0x16 => self.announcement.copy_from_slice(&body.words[..6]),
            0x17 if (arg >> 22) & 3 != 2 => self.setup = arg,
            0x17 => return Err(0),
            0x19..=0x21 => return self.discover(cmd, seat, edge, arg),
            0x26 if self.linked(other) && other.response.is_some() => {
                return Ok(Body::default());
            }
            0x26 => {
                self.notice = 0;
                return Ok(core::mem::take(&mut self.incoming));
            }
            0x27 => {}
            0x30 if !self.host() && self.role != Role::Client => return Err(1),
            0x30 if arg & 1 == 0 => {}
            0x30 if self.host() => {
                if self.linked(other) {
                    other.disconnected();
                }
                self.peer = 0;
                self.incoming = Body::default();
                self.notice = 0;
            }
            0x30 if self.role == Role::Client => self.leave(),
            0x37 if self.host() && self.outgoing.len > 0 => {
                self.transmit = Some(next_slot(edge));
                self.notice = 0;
            }
            _ => return Err(1),
        }
        Ok(Body::default())
    }
}

fn data_length(body: &Body, host: bool) -> u32 {
    body.words[0] >> if host { 0 } else { 8 }
}

fn valid_data(body: &Body, host: bool) -> bool {
    let bytes = data_length(body, host);
    (1..=if host { 87 } else { 16 }).contains(&bytes)
        && (host || body.words[0].to_le_bytes()[0] == 0)
        && u32::from(body.len) == 1 + bytes.div_ceil(4)
}
