// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance Wireless Adapter (AGB-015, RFU).
//!
//! ## Used in
//!
//! AGB and AGS link sockets. The Micro has a different plug (OXY-004) \[1].
//!
//! ## Overview
//!
//! Each console has a private SPI link to its adapter. Only radio packets
//! cross between the two adapters. Normal32 shifts MSB first, with SC from
//! the console at master/64 during identification and usually master/8 for
//! commands. An adapter can take SC to interrupt the console with an event.
//! The existing SIO shifter owns the busy flag and serial IRQ \[1]\[2].
//!
//! ## Register / port map
//!
//! GBA addresses in hex, see also the parent module \[1].
//!
//! ```text
//! 04000120 RW SIODATA32  full duplex word
//! 04000128 RW SIOCNT     12 Normal32, 14 IRQ, 7 start, 3 SO, 2 SI,
//!                         1 fast, 0 console supplies SC
//! 04000134 RW RCNT       GPIO 80A0 -> 80A2 -> 80A0 pulses reset on SD
//!
//! Command   words in -> out       (hex opcode, decimal word counts)
//! 10        0 -> 0     reset protocol, keep identification
//! 11..13    0 -> 1     link levels, hardware version, system state
//! 14,15     0 -> list  slots, configuration
//! 16,17     6,1 -> 0   opaque announcement, link parameters
//! 19..1B    0 -> list  open (empty reply), poll clients, close admission
//! 1C..1E    0 -> list  start scan (empty), read rooms, finish scan
//! 1F        1 -> 0     request host by ID
//! 20,21     0 -> 1     poll, finish joining
//! 24,25     1..23 -> 0 send, send and wait
//! 26        0 -> list  drain one received packet
//! 27,37     0 -> 0     wait, retransmit and wait
//! 30        1 -> 0     disconnect by slot mask
//! 3D        0 -> 0     sleep until SD reset and identification
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. Identification exchanges the little-endian pairs of NINTENDO, then
//!    8001. The console sends its pair low and acknowledges the previous
//!    high half by complementing it. The adapter does the converse. Initial
//!    filler varies. Advance when both halves agree. Accept either console
//!    divider (GBATEK describes fast login, the capture uses slow).
//!    Consensus for the words \[1]\[2], single-source for the pulse \[2].
//! 2. A 9966 prefix precedes an eight-bit payload word count and opcode.
//!    The listening end sends 80000000. Replies add 80 hex to the opcode.
//!    EE with one word reports bad parameters (0), state (1) or opcode (2).
//!    Between words the console lowers SO, waits for high SI, then raises
//!    SO until SI falls. Inverted transfers exchange these roles. Consensus
//!    for framing \[1]\[2], single-source for ready lines and errors \[2]\[3].
//! 3. Scans report one word of ID and next slot above it, then the six
//!    announcement words unchanged. The host accepts a client's response
//!    to a beacon. Closing the room keeps the established link. The client
//!    sees 01000000 while connecting, then its ID and slot. System status
//!    packs role, occupied client bit and local ID from high to low. Link
//!    levels are bytes by slot. A departing client leaves a reservation
//!    until the host clears it. Setup bits 16..17 subtract from four
//!    available client slots. The channel selector 10 binary is invalid.
//!    Single-source \[2]\[4].
//! 4. Host data length occupies bits 0..6 (up to 87 bytes), client zero
//!    bits 8..12 (up to 16). Keep low bytes of a partial word. Each side
//!    buffers just one packet. The client stages its response until a host
//!    send. A header alone may repeat up to four bytes of the last word
//!    buffer. Reading drains the receive buffer. Single-source \[2].
//! 5. After a wait reply the adapter clocks 99660028 for transfer, 27 for
//!    timeout or 29 for disconnect, then clocks in the console's matching
//!    acknowledgement. Setup's low byte counts 60 Hz frames, zero disables
//!    timeout. Single-source \[2]\[3].
//! 6. The lossless local pair uses the six radio opportunities per device
//!    frame and 24-opportunity beacon cadence observed in \[4]. Slot zero
//!    responds about 334 us after a host transmission. Publish both packets
//!    and completion events together at this boundary. A stopped console
//!    holds the reverse clock at its current level until it resumes. The
//!    radio and the other socket continue independently. Use a fixed phase,
//!    monotonic seat-specific IDs instead of RF entropy, full signal for
//!    live links and a single client in slot zero. A failed finish reports
//!    the failure bit and an invalid slot \[3]. These are deterministic
//!    model choices.
//!
//! ## Known unknowns
//!
//! - U-3403 — radio phase, ready and reverse clock timing, loss and retries.
//! - U-2677 — Normal and GPIO pin synchronization.
//!
//! ## References
//!
//! 1. Martin Korth, GBATEK, [archived sections](https://github.com/afska/gba-link-connection/blob/e4095caec70e778c351542a48bc35c7d2d2f3a50/docs/gbatek.md),
//!    `docs/gbatek.md:15-104,289-296,347-485`.
//! 2. Corwin, afska and davidgfnet, [Wireless Adapter observations](https://github.com/afska/gba-link-connection/blob/e4095caec70e778c351542a48bc35c7d2d2f3a50/docs/wireless_adapter.md),
//!    `docs/wireless_adapter.md:64-205,208-339,340-441,445-502,516-557`.
//! 3. afska, [homebrew driver](https://github.com/afska/gba-link-connection/blob/e4095caec70e778c351542a48bc35c7d2d2f3a50/lib/LinkRawWireless.hpp),
//!    `lib/LinkRawWireless.hpp:727-773,930-952,1031-1106,1383-1452,1475-1541`.
//! 4. davidgfnet, [RF observations](https://github.com/davidgfnet/gba-rfu-docs/blob/7b06f8c4b2d69a54e26e256aec5eb49f87428e93/docs/RF_LAYER.md),
//!    `docs/RF_LAYER.md:184-211,250-293,310-382`.

use top_state::Pod;
use top_time::{GbaTimebase, gba::MasterCycle};

use super::{Mode, Sio, SioPins, SioSignals};
use radio::Station;

mod radio;

const FRAME: u64 = GbaTimebase::TICKS_PER_SECOND / 60;
const HALF_BIT: u64 = 4 * GbaTimebase::MASTER_CYCLE;
const HEADER: u32 = 0x9966_0000;
const LISTEN: u32 = 0x8000_0000;
const LOGIN: [u16; 5] = [0x494e, 0x544e, 0x4e45, 0x4f44, 0x8001];
const CAPACITY: usize = 1 + 22;
type Reply = Result<Body, u32>;

#[derive(Clone, Copy, Default, Pod)]
struct Body {
    #[id(1)]
    len: u8,
    #[id(2)]
    words: [u32; CAPACITY],
}

impl Body {
    fn one(word: u32) -> Self {
        let mut body = Self::default();
        body.push(word);
        body
    }

    fn push(&mut self, word: u32) {
        self.words[usize::from(self.len)] = word;
        self.len += 1;
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Pod)]
enum Phase {
    #[default]
    Login = 0,
    Command = 1,
    Arguments = 2,
    Reply = 3,
    Payload = 4,
    Waiting = 5,
    Event = 6,
    EventAck = 7,
    Sleep = 8,
}

#[repr(u8)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Pod)]
enum Ready {
    #[default]
    Idle = 0,
    AwaitLow = 1,
    Asserted = 2,
}

/// Each socket has its own shifter, packet continuation and clock direction.
#[derive(Clone, Copy, Default, Pod)]
struct Port {
    #[id(1)]
    phase: Phase,
    #[id(2)]
    pair: u8,
    #[id(3)]
    previous: u16,
    #[id(4)]
    shift: u32,
    #[id(5)]
    ready: Ready,
    #[id(6)]
    opcode: u8,
    #[id(7)]
    count: u8,
    #[id(8)]
    cursor: u8,
    #[id(9)]
    body: Body,
    #[id(10)]
    timeout: Option<u64>,
    #[id(11)]
    clock: Option<u64>,
    #[id(12)]
    low: bool,
}

impl Port {
    fn next(&self) -> u64 {
        self.clock.or(self.timeout).unwrap_or(u64::MAX)
    }

    fn inverted(&self) -> bool {
        matches!(self.phase, Phase::Event | Phase::EventAck)
    }

    fn drives_clock(&self, sio: &Sio) -> bool {
        self.inverted() && sio.mode() == Mode::Normal32 && !sio.internal() && sio.remaining != 0
    }

    fn valid(&self, sio: &Sio, paused: bool) -> bool {
        usize::from(self.pair) < LOGIN.len()
            && usize::from(self.body.len) <= CAPACITY
            && (self.timeout.is_none() || self.phase == Phase::Waiting)
            && (!self.low || self.drives_clock(sio))
            && self.clock.is_some() == (!paused && self.drives_clock(sio))
            && match self.phase {
                Phase::Arguments => {
                    self.cursor < self.count
                        && usize::from(self.body.len) == usize::from(self.cursor).min(CAPACITY)
                }
                Phase::Payload => self.cursor < self.body.len,
                Phase::Event | Phase::EventAck => matches!(self.opcode, 0x27..=0x29),
                _ => self.cursor == 0,
            }
    }

    fn output(&self) -> u32 {
        match self.phase {
            Phase::Login if self.previous == 0 => 0,
            Phase::Login => {
                (u32::from(LOGIN[usize::from(self.pair)]) << 16) | u32::from(!self.previous)
            }
            Phase::Reply => HEADER | (u32::from(self.body.len) << 8) | u32::from(self.opcode),
            Phase::Payload => self.body.words[usize::from(self.cursor)],
            Phase::Event => HEADER | u32::from(self.opcode),
            Phase::Sleep => u32::MAX,
            _ => LISTEN,
        }
    }

    fn identify(&mut self, word: u32) {
        let [a, b, c, d] = word.to_le_bytes();
        let data = u16::from_le_bytes([a, b]);
        let echoed = !u16::from_le_bytes([c, d]);
        if data != LOGIN[usize::from(self.pair)] {
            self.pair = 0;
            self.previous = if data == LOGIN[0] { data } else { 0 };
            return;
        }
        if data == 0x8001 {
            if echoed == self.previous && echoed == LOGIN[3] {
                self.phase = Phase::Command;
            }
            self.previous = 0;
            self.pair = 0;
        } else {
            if self.previous == data && echoed == data {
                self.pair += 1;
            }
            self.previous = data;
        }
    }

    fn respond(&mut self, reply: Reply) {
        self.phase = Phase::Reply;
        self.cursor = 0;
        self.body = match reply {
            Ok(body) => {
                self.opcode |= 0x80;
                body
            }
            Err(code) => {
                self.opcode = 0xee;
                Body::one(code)
            }
        };
    }

    /// Returns true only on the last incoming word of a complete request.
    fn consume(&mut self, word: u32, edge: u64, station: &Station) -> bool {
        match self.phase {
            Phase::Login => self.identify(word),
            Phase::Command if word >> 16 == HEADER >> 16 => {
                let [cmd, len, ..] = word.to_le_bytes();
                self.opcode = cmd;
                self.count = len;
                self.body = Body::default();
                if len == 0 {
                    return true;
                }
                self.phase = Phase::Arguments;
            }
            Phase::Arguments => {
                // Drain an oversized request without interpreting its tail
                // as commands. The error appears in the usual reply slot.
                if usize::from(self.cursor) < CAPACITY {
                    self.body.push(word);
                }
                self.cursor += 1;
                return self.cursor == self.count;
            }
            Phase::Reply if self.body.len != 0 => self.phase = Phase::Payload,
            Phase::Reply => match self.opcode {
                0xa5 | 0xa7 | 0xb7 => {
                    self.phase = Phase::Waiting;
                    let delay = station.timeout();
                    self.timeout = (delay != 0).then(|| edge.saturating_add(delay));
                }
                0xbd => self.phase = Phase::Sleep,
                _ => self.phase = Phase::Command,
            },
            Phase::Payload => {
                self.cursor += 1;
                if self.cursor == self.body.len {
                    self.cursor = 0;
                    self.phase = Phase::Command;
                }
            }
            Phase::Event => self.phase = Phase::EventAck,
            Phase::EventAck if word == HEADER | u32::from(self.opcode | 0x80) => {
                self.phase = Phase::Command;
            }
            _ => {}
        }
        false
    }

    fn latch_event(&mut self, station: &mut Station, edge: u64) {
        if self.phase == Phase::Waiting && (station.notice != 0 || self.timeout == Some(edge)) {
            self.opcode = if station.notice == 0 {
                0x27
            } else {
                core::mem::take(&mut station.notice)
            };
            self.timeout = None;
            self.phase = Phase::Event;
        }
    }

    fn idle_si(&mut self, internal: bool, so: bool) -> bool {
        if !internal {
            return so;
        }
        match (self.ready, so) {
            (Ready::AwaitLow, false) => self.ready = Ready::Asserted,
            (Ready::Asserted, true) => self.ready = Ready::Idle,
            _ => {}
        }
        self.ready == Ready::Asserted
    }

    /// Both shifters sample the same rising SC edge. A cancelled Normal
    /// transfer never reaches the packet decoder.
    fn pins(&mut self, sio: &mut Sio, tick: MasterCycle, shift: bool) -> (SioSignals, Option<u32>) {
        let active = sio.mode() == Mode::Normal32 && sio.remaining != 0;
        if sio.mode() != Mode::Normal32 {
            self.shift = 0;
            return (sio.resolve_detached(tick, shift), None);
        }
        let sc_low = sio.detached_low() & 1 != 0 || (self.low && self.drives_clock(sio));
        if shift {
            sio.present(sc_low);
        }
        let mut pins = SioPins::from_bits(!sio.detached_low());
        pins.sc = !sc_low;
        let rising = shift && pins.sc && sio.pins_low & 1 != 0;
        let si = if !active {
            self.shift = 0;
            self.idle_si(sio.internal(), pins.so)
        } else if sc_low || rising {
            self.output() & (1 << (sio.remaining - 1)) != 0
        } else {
            sio.pins_low & 4 == 0
        };
        pins.si &= si;
        let signal = sio.receive(tick, pins, shift);
        if active && rising && (sio.internal() != self.inverted()) {
            self.shift = (self.shift << 1) | u32::from(pins.so);
            if sio.remaining == 0 {
                self.clock = None;
                self.ready = if sio.internal() && self.phase != Phase::Login {
                    Ready::AwaitLow
                } else {
                    Ready::Idle
                };
                return (signal, Some(core::mem::take(&mut self.shift)));
            }
        }
        (signal, None)
    }
}

/// One optional GBA link instance, including both ends and the radio schedule.
#[derive(Clone, Copy, Default, Pod)]
pub struct WirelessPair {
    #[id(1)]
    ports: [Port; 2],
    #[id(2)]
    radios: [Station; 2],
}

impl WirelessPair {
    pub fn next(&self) -> u64 {
        self.ports
            .iter()
            .map(Port::next)
            .chain(self.radios.iter().map(Station::next))
            .min()
            .unwrap_or(u64::MAX)
    }

    pub fn valid(&self, seats: [(&Sio, bool); 2]) -> bool {
        self.ports
            .iter()
            .zip(seats)
            .all(|(port, (sio, paused))| port.valid(sio, paused))
            && self.radios[0].valid(&self.radios[1], 0)
            && self.radios[1].valid(&self.radios[0], 1)
    }

    pub fn reset(&mut self, seat: usize) {
        self.ports[seat] = Port::default();
        let [a, b] = &mut self.radios;
        if seat == 0 {
            a.reset(b);
        } else {
            b.reset(a);
        }
    }

    /// Radio deadlines precede serial sampling at the same reference edge.
    pub fn advance(&mut self, edge: u64) {
        let [a, b] = &mut self.radios;
        a.advance(b, 0, edge);
        b.advance(a, 1, edge);
        for (port, station) in self.ports.iter_mut().zip(&mut self.radios) {
            port.latch_event(station, edge);
            if port.clock == Some(edge) {
                port.low = !port.low;
                port.clock = Some(edge.saturating_add(HALF_BIT));
            }
        }
    }

    /// Both sockets have now seen their bus writes. A peer can have
    /// disconnected on this edge, even if its socket was visited last.
    /// Arm SC here so an idle stretch cannot defer the first event bit.
    pub fn settle(&mut self, edge: u64, seats: [(&Sio, bool); 2]) {
        for ((port, station), (sio, paused)) in
            self.ports.iter_mut().zip(&mut self.radios).zip(seats)
        {
            port.latch_event(station, edge);
            if !port.drives_clock(sio) {
                port.low = false;
                port.clock = None;
            } else if paused {
                port.clock = None;
            } else {
                port.clock
                    .get_or_insert_with(|| edge.saturating_add(HALF_BIT));
            }
        }
    }

    /// Resolve in physical socket order. This also fixes the tie break for
    /// simultaneous resets and commands independently of CPU visit order.
    pub fn resolve(
        &mut self,
        seat: usize,
        sio: &mut Sio,
        tick: MasterCycle,
        edge: u64,
        shift: bool,
    ) -> SioSignals {
        if sio.mode() == Mode::Gpio && sio.rcnt & 0x22 == 0x22 {
            self.reset(seat);
        }
        let port = &mut self.ports[seat];
        let (signal, word) = port.pins(sio, tick, shift);
        if let Some(word) = word {
            let [a, b] = &mut self.radios;
            let (station, peer) = if seat == 0 { (a, b) } else { (b, a) };
            if port.consume(word, edge, station) {
                let reply = if usize::from(port.count) > CAPACITY {
                    Err(0)
                } else {
                    station.command(peer, seat, edge, port.opcode, &port.body)
                };
                port.respond(reply);
            }
        }
        signal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfu_invalid_saved_continuations_are_rejected() {
        let sio = Sio::COLD;
        let sockets = [(&sio, false); 2];
        let mut pair = WirelessPair::default();
        assert!(pair.valid(sockets));
        pair.ports[0].pair = 5;
        assert!(!pair.valid(sockets));
        pair.reset(0);
        pair.ports[0].phase = Phase::Payload;
        pair.ports[0].body.len = 23;
        pair.ports[0].cursor = 23;
        assert!(!pair.valid(sockets));
        pair.reset(0);
        pair.ports[1].clock = Some(19);
        assert!(!pair.valid(sockets));
        pair.reset(1);
        pair.radios[0].notice = 0xff;
        assert!(!pair.valid(sockets));
    }
}
