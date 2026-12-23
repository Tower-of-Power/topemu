// SPDX-License-Identifier: MPL-2.0
//! System stream demultiplexer, ISO/IEC 11172-1 \[3] §2.4.3.

use top_state::{Pod, StateError};

const PACK_START: u8 = 0xba;
const SYSTEM_HEADER: u8 = 0xbb;
const STREAM_END: u8 = 0xb9;
/// Lowest `stream_id` of a packet.
const FIRST_STREAM: u8 = 0xbc;
const PRIVATE_STREAM_2: u8 = 0xbf;
const MAX_STUFFING: u8 = 16;
const PACK_BYTES: u8 = 8;
const STAMP_BYTES: u8 = 5;

/// First `stream_id` of the 32 audio streams.
pub const FIRST_AUDIO_STREAM: u8 = 0xc0;
/// First `stream_id` of the 16 video streams.
pub const FIRST_VIDEO_STREAM: u8 = 0xe0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    /// Looking for a start code.
    Search = 0,
    /// Collecting the fields of a pack header.
    Pack = 1,
    /// Reading a 16-bit length, high byte then low byte.
    LengthHigh = 2,
    LengthLow = 3,
    /// Passing over a system header.
    SystemHeader = 4,
    /// At the stuffing bytes of a packet header.
    Stuffing = 5,
    /// At the second byte of the buffer size field.
    BufferSize = 6,
    /// At the byte that announces the time stamps.
    StampKind = 7,
    /// Collecting time stamps.
    Stamps = 8,
    Payload = 9,
}

/// Something found in the stream. Time stamps count a 90 kHz clock, modulo 2³³.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// Pack header. `mux_rate` is in units of 50 bytes per second.
    Pack { clock_reference: u64, mux_rate: u32 },
    /// Header of a packet, before its first payload bytes.
    Packet {
        stream: u8,
        presentation: Option<u64>,
        decoding: Option<u64>,
    },
    /// Payload bytes of the current packet. One packet can give several.
    Payload { stream: u8, data: &'a [u8] },
    /// `iso_11172_end_code`.
    End,
    /// A forbidden header. The search for a start code resumes after it.
    Malformed,
}

/// Incremental demultiplexer. The whole value is its saved state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Demultiplexer {
    #[id(1)]
    phase: Phase,
    /// The last three bytes seen while searching, newest in the low byte.
    #[id(2)]
    window: u32,
    /// Start code byte of the current unit.
    #[id(3)]
    stream: u8,
    /// Bytes left in the current packet or system header.
    #[id(4)]
    remaining: u16,
    /// Stuffing bytes seen in this packet header.
    #[id(5)]
    stuffing: u8,
    /// Header bytes collected so far, and how many are needed.
    #[id(6)]
    held: [u8; 10],
    #[id(7)]
    count: u8,
    #[id(8)]
    needed: u8,
}

impl Default for Demultiplexer {
    fn default() -> Self {
        Self::new()
    }
}

/// `window` content that cannot be part of a start code prefix.
const NO_PREFIX: u32 = 0x00ff_ffff;

impl Demultiplexer {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: Phase::Search,
            window: NO_PREFIX,
            stream: 0,
            remaining: 0,
            stuffing: 0,
            held: [0; 10],
            count: 0,
            needed: 0,
        }
    }

    /// Reads from `input` up to the next event. Returns the bytes consumed and
    /// the event, or no event when the input ran out.
    pub fn next<'a>(&mut self, input: &'a [u8]) -> (usize, Option<Event<'a>>) {
        let mut at = 0;
        while at < input.len() {
            if self.phase == Phase::Payload {
                let count = usize::from(self.remaining).min(input.len() - at);
                let data = &input[at..at + count];
                self.remaining -= u16::try_from(count).unwrap_or(self.remaining);
                if self.remaining == 0 {
                    self.search();
                }
                let stream = self.stream;
                return (at + count, Some(Event::Payload { stream, data }));
            }
            let event = self.byte(input[at]);
            at += 1;
            if event.is_some() {
                return (at, event);
            }
        }
        (at, None)
    }

    /// Checks a restored value.
    ///
    /// # Errors
    /// Rejects field combinations that [`Self::next`] cannot produce.
    pub fn validate(&self) -> Result<(), StateError> {
        let in_unit = match self.phase {
            Phase::Search | Phase::LengthHigh | Phase::LengthLow => true,
            Phase::Pack => self.needed == PACK_BYTES && self.count < self.needed,
            Phase::Stamps => {
                (self.needed == STAMP_BYTES || self.needed == 2 * STAMP_BYTES)
                    && (1..self.needed).contains(&self.count)
                    && self.remaining != 0
            }
            Phase::SystemHeader
            | Phase::Stuffing
            | Phase::BufferSize
            | Phase::StampKind
            | Phase::Payload => self.remaining != 0,
        };
        if in_unit && self.window <= NO_PREFIX && self.stuffing <= MAX_STUFFING {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    const fn search(&mut self) {
        self.phase = Phase::Search;
        self.window = NO_PREFIX;
    }

    const fn malformed(&mut self) -> Option<Event<'static>> {
        self.search();
        Some(Event::Malformed)
    }

    const fn collect(&mut self, phase: Phase, needed: u8) {
        self.phase = phase;
        self.held = [0; 10];
        self.count = 0;
        self.needed = needed;
    }

    /// Stores one header byte and reports whether the field is complete.
    fn hold(&mut self, byte: u8) -> bool {
        self.held[usize::from(self.count)] = byte;
        self.count += 1;
        self.count == self.needed
    }

    fn byte(&mut self, byte: u8) -> Option<Event<'static>> {
        match self.phase {
            Phase::Search => return self.start_code(byte),
            Phase::Pack => {
                if self.hold(byte) {
                    return self.pack();
                }
            }
            Phase::LengthHigh => {
                self.remaining = u16::from(byte) << 8;
                self.phase = Phase::LengthLow;
            }
            Phase::LengthLow => {
                self.remaining |= u16::from(byte);
                return self.sized();
            }
            // Reached only through `next`, which handles payload itself.
            Phase::Payload => {}
            Phase::SystemHeader => {
                self.remaining -= 1;
                if self.remaining == 0 {
                    self.search();
                }
            }
            Phase::Stuffing | Phase::BufferSize | Phase::StampKind | Phase::Stamps => {
                self.remaining -= 1;
                let event = self.packet_header(byte);
                // A packet too short for its own header.
                if event.is_none() && self.remaining == 0 {
                    return self.malformed();
                }
                return event;
            }
        }
        None
    }

    fn start_code(&mut self, byte: u8) -> Option<Event<'static>> {
        if self.window != 1 {
            self.window = ((self.window << 8) | u32::from(byte)) & NO_PREFIX;
            return None;
        }
        self.window = NO_PREFIX;
        self.stream = byte;
        match byte {
            STREAM_END => return Some(Event::End),
            PACK_START => self.collect(Phase::Pack, PACK_BYTES),
            SYSTEM_HEADER | FIRST_STREAM.. => self.phase = Phase::LengthHigh,
            _ => {}
        }
        None
    }

    fn pack(&mut self) -> Option<Event<'static>> {
        let [a, b, c, d, e, f, g, h, ..] = self.held;
        let clock = stamp([a, b, c, d, e], 0b0010);
        self.search();
        match clock {
            Some(clock_reference) if f & 0x80 != 0 && h & 1 != 0 => Some(Event::Pack {
                clock_reference,
                mux_rate: u32::from_be_bytes([0, f & 0x7f, g, h]) >> 1,
            }),
            _ => Some(Event::Malformed),
        }
    }

    /// The length field is complete.
    fn sized(&mut self) -> Option<Event<'static>> {
        if self.stream == SYSTEM_HEADER {
            self.phase = Phase::SystemHeader;
            if self.remaining == 0 {
                self.search();
            }
            return None;
        }
        if self.stream == PRIVATE_STREAM_2 {
            return Some(self.packet(None, None));
        }
        if self.remaining == 0 {
            return self.malformed();
        }
        self.stuffing = 0;
        self.phase = Phase::Stuffing;
        None
    }

    fn packet_header(&mut self, byte: u8) -> Option<Event<'static>> {
        match self.phase {
            Phase::Stuffing if byte == 0xff => {
                if self.stuffing == MAX_STUFFING {
                    return self.malformed();
                }
                self.stuffing += 1;
                None
            }
            Phase::Stuffing if byte >> 6 == 0b01 => {
                self.phase = Phase::BufferSize;
                None
            }
            Phase::BufferSize => {
                self.phase = Phase::StampKind;
                None
            }
            Phase::Stamps => {
                if self.hold(byte) {
                    return self.stamps();
                }
                None
            }
            _ => {
                match byte >> 4 {
                    0b0010 => self.collect(Phase::Stamps, STAMP_BYTES),
                    0b0011 => self.collect(Phase::Stamps, 2 * STAMP_BYTES),
                    0 if byte == 0x0f => return Some(self.packet(None, None)),
                    _ => return self.malformed(),
                }
                self.hold(byte);
                None
            }
        }
    }

    fn stamps(&mut self) -> Option<Event<'static>> {
        let [a, b, c, d, e, f, g, h, i, j] = self.held;
        let both = self.needed == 2 * STAMP_BYTES;
        let presentation = stamp([a, b, c, d, e], if both { 0b0011 } else { 0b0010 });
        let decoding = stamp([f, g, h, i, j], 0b0001);
        if presentation.is_none() || (both && decoding.is_none()) {
            return self.malformed();
        }
        Some(self.packet(presentation, decoding.filter(|_| both)))
    }

    const fn packet(&mut self, presentation: Option<u64>, decoding: Option<u64>) -> Event<'static> {
        if self.remaining == 0 {
            self.search();
        } else {
            self.phase = Phase::Payload;
        }
        Event::Packet {
            stream: self.stream,
            presentation,
            decoding,
        }
    }
}

/// A 33-bit time stamp: a 4-bit tag, then 3, 15 and 15 bits, each group
/// followed by a marker bit.
fn stamp(bytes: [u8; 5], tag: u8) -> Option<u64> {
    let [a, b, c, d, e] = bytes;
    if a >> 4 != tag || (a & c & e & 1) == 0 {
        return None;
    }
    let high = u64::from((a >> 1) & 7) << 30;
    let middle = u64::from(u16::from_be_bytes([b, c]) >> 1) << 15;
    Some(high | middle | u64::from(u16::from_be_bytes([d, e]) >> 1))
}
