// SPDX-License-Identifier: MPL-2.0
//! Framing for the CPU and macro command streams (quirks 6–11).

use top_state::pod_struct;

use crate::signed;

pub(crate) const MAX_BODY: usize = 254;
const END: u16 = 0xbeef;

const HEADER: u8 = 0;
const BODY: u8 = 1;
const REQUIRED_END: u8 = 2;
const READY: u8 = 3;
const OPTIONAL_END: u8 = 4;

#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Packet framing and strip continuation have independent latches"
)]
pub(crate) struct Parser {
    header: u16,
    body: [u16; MAX_BODY],
    received: u8,
    target: u8,
    phase: u8,
    optional_end: bool,
    streaming: bool,
    shared_prefix: bool,
    strip_odd: bool,
}

pod_struct!(Parser {
    1 => header: u16,
    2 => body: [u16; MAX_BODY],
    3 => received: u8 => 0..255,
    4 => target: u8 => 0..255,
    5 => phase: u8 => 0..5,
    6 => optional_end: bool,
    7 => streaming: bool,
    8 => shared_prefix: bool,
    9 => strip_odd: bool,
});

impl Default for Parser {
    fn default() -> Self {
        Self {
            header: 0,
            body: [0; MAX_BODY],
            received: 0,
            target: 0,
            phase: HEADER,
            optional_end: false,
            streaming: false,
            shared_prefix: false,
            strip_odd: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Packet<'a> {
    pub op: u8,
    pub option: u8,
    pub body: &'a [u16],
    pub shared_prefix: bool,
    pub strip_odd: bool,
}

impl Parser {
    pub fn idle(&self) -> bool {
        matches!(self.phase, HEADER | OPTIONAL_END)
    }

    pub fn debug_packet(&self) -> Option<(u16, u8, u8)> {
        (!self.idle()).then_some((self.header, self.received, self.target))
    }

    pub fn ready(&self) -> Option<Packet<'_>> {
        (self.phase == READY).then(|| Packet {
            op: (self.header >> 12) as u8,
            option: ((self.header >> 8) & 15) as u8,
            body: &self.body[..usize::from(self.received)],
            shared_prefix: self.shared_prefix,
            strip_odd: self.strip_odd,
        })
    }

    pub fn complete(&mut self) {
        if self.streaming {
            self.complete_stream_group();
        } else {
            self.phase = if self.optional_end {
                OPTIONAL_END
            } else {
                HEADER
            };
        }
    }

    fn complete_stream_group(&mut self) {
        self.phase = BODY;
        self.received = 0;
        let op = (self.header >> 12) as u8;
        if op & 1 == 0 {
            return;
        }
        let option = ((self.header >> 8) & 15) as u8;
        let primitive = Primitive::layout(op, option);
        let width = usize::from(primitive.vertex_words);
        let initial = usize::from(primitive.initial);
        let color_words = usize::from(option == 2);
        if primitive.triangles() {
            self.body.copy_within(width..initial, 0);
        }
        let start = initial + color_words;
        self.body.copy_within(start..start + width, initial - width);
        self.received = primitive.initial;
        self.shared_prefix = true;
        self.strip_odd ^= primitive.triangles();
    }

    pub fn valid(&self) -> bool {
        if self.phase == HEADER {
            return true;
        }
        let mut initial = Self::default();
        if initial.header(self.header, self.optional_end)
            || self.target != initial.target
            || self.streaming != initial.streaming
        {
            return false;
        }
        match self.phase {
            BODY => self.received < self.target,
            REQUIRED_END => !self.optional_end && !self.streaming && self.received == self.target,
            READY => self.received == self.target,
            OPTIONAL_END => self.optional_end && !self.streaming,
            _ => false,
        }
    }

    /// Returns true on a command stream error.
    pub fn push(&mut self, word: u16, ntrm: bool) -> bool {
        match self.phase {
            OPTIONAL_END if word == END => {
                self.phase = HEADER;
                false
            }
            HEADER | OPTIONAL_END => self.header(word, ntrm),
            BODY => {
                let Some(slot) = self.body.get_mut(usize::from(self.received)) else {
                    self.phase = HEADER;
                    return true;
                };
                *slot = word;
                self.received += 1;
                if self.received >= self.target {
                    self.end_body();
                }
                false
            }
            REQUIRED_END => {
                self.phase = if word == END { READY } else { HEADER };
                word != END
            }
            _ => false,
        }
    }

    fn header(&mut self, word: u16, ntrm: bool) -> bool {
        self.header = word;
        self.received = 0;
        self.target = 0;
        self.optional_end = ntrm;
        self.streaming = false;
        self.shared_prefix = false;
        self.strip_odd = false;
        let op = (word >> 12) as u8;
        let option = ((word >> 8) & 15) as u8;
        let length = word.to_le_bytes()[0];
        let Some(shape) = shape(op, option) else {
            self.phase = HEADER;
            return true;
        };
        match shape {
            Shape::Nop if length == 0 => {
                self.phase = READY;
                self.optional_end = false;
                return false;
            }
            Shape::Nop if ntrm => {}
            Shape::Primitive if length == 0 => {
                self.streaming = true;
                self.target = Primitive::layout(op, option).group_words();
            }
            Shape::Fixed(words) if length == words + 1 || (ntrm && length > words) => {
                self.target = words;
            }
            Shape::Primitive | Shape::Variable if length != 0 => self.target = length - 1,
            _ => {
                self.phase = HEADER;
                return true;
            }
        }
        if self.target == 0 {
            self.end_body();
        } else {
            self.phase = BODY;
        }
        false
    }

    fn end_body(&mut self) {
        self.phase = if self.optional_end || self.streaming {
            READY
        } else {
            REQUIRED_END
        };
    }
}

enum Shape {
    Nop,
    Fixed(u8),
    Primitive,
    Variable,
}

fn shape(op: u8, option: u8) -> Option<Shape> {
    use Shape::{Fixed, Nop, Primitive, Variable};

    match (op, option) {
        (0, 0) => Some(Nop),
        (1..=4, 0..=2 | 8..=10) | (1 | 2, 4..=6) => Some(Primitive),
        (6, 0..=2) | (10, 1) => Some(Variable),
        (7, 0 | 1) | (8, 12 | 15) => Some(Fixed(2)),
        (8, 0 | 10) | (10, 4 | 6) => Some(Fixed(16)),
        (8, 1) | (10, 5 | 7) => Some(Fixed(9)),
        (8, 2 | 3) | (10, 3) => Some(Fixed(3)),
        (8, 4) => Some(Fixed(5)),
        (8, 6 | 9 | 13) | (9, 0..=12) | (12, 0) | (14, 1..=3) => Some(Fixed(1)),
        (8, 7 | 8) => Some(Fixed(4)),
        (8, 11) | (10, 0) => Some(Fixed(6)),
        (10, 2 | 8..=15) | (13, 0..=12) | (15, 1..=3) => Some(Fixed(0)),
        _ => None,
    }
}

/// A primitive packet's per-vertex layout and grouping.
#[derive(Clone, Copy)]
pub(crate) struct Primitive {
    pub count: usize,
    pub option: u8,
    op: u8,
    initial: u8,
    final_words: u8,
    vertex_words: u8,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ModelVertex {
    pub position: [i16; 3],
    pub normal: Option<[i16; 3]>,
    pub color: u16,
    pub uv: [u8; 2],
}

impl Primitive {
    pub fn decode(packet: Packet<'_>) -> Option<Self> {
        let mut layout = Self::layout(packet.op, packet.option);
        let group = usize::from(layout.group_words());
        let words = packet.body.len();
        if words < group {
            return None;
        }
        let step = if layout.op & 1 == 0 {
            group
        } else {
            usize::from(layout.final_words)
        };
        let remaining = words - group;
        layout.count = 1 + remaining / step;
        (remaining % step == 0).then_some(layout)
    }

    fn layout(op: u8, option: u8) -> Self {
        let vertices = if op < 3 { 3 } else { 2 };
        let vertex_words = match option {
            0 => 4,
            1 => 7,
            4 | 6 => 5,
            5 => 8,
            9 => 6,
            _ => 3,
        };
        let final_words = vertex_words
            + match option {
                2 => 4,
                6 | 10 => 3,
                _ => 0,
            };
        Self {
            count: 0,
            option,
            op,
            initial: (vertices - 1) * vertex_words,
            final_words,
            vertex_words,
        }
    }

    fn group_words(self) -> u8 {
        self.initial + self.final_words
    }

    pub fn triangles(self) -> bool {
        self.op < 3
    }

    pub fn reverse_winding(self, index: usize, strip_odd: bool) -> bool {
        self.op == 1 && ((index & 1 != 0) ^ strip_odd)
    }

    pub fn new_vertices(self, index: usize, shared_prefix: bool) -> u32 {
        if shared_prefix || (index != 0 && self.op & 1 != 0) {
            1
        } else if self.triangles() {
            3
        } else {
            2
        }
    }

    pub fn vertex(self, body: &[u16], facet: usize, vertex: usize, color: u16) -> ModelVertex {
        let width = usize::from(self.vertex_words);
        let initial = usize::from(self.initial);
        let final_words = usize::from(self.final_words);
        let shared = initial / width;
        let completing = vertex == shared;
        let start = if self.op & 1 == 0 {
            facet * (initial + final_words) + vertex * width
        } else {
            let stream_index = facet + vertex;
            if stream_index < shared {
                stream_index * width
            } else {
                initial + (stream_index - shared) * final_words
            }
        };
        let has_final_layout = completing || (self.op & 1 != 0 && start >= initial);
        let mut words = body[start..].iter().copied();
        let mut result = ModelVertex {
            color,
            ..ModelVertex::default()
        };
        match self.option {
            0 | 1 => result.color = words.next().unwrap_or_default() & 0x0fff,
            2 if has_final_layout => result.color = words.next().unwrap_or_default() & 0x0fff,
            4..=6 => {
                result.uv =
                    core::array::from_fn(|_| words.next().unwrap_or_default().to_le_bytes()[0]);
            }
            _ => {}
        }
        result.position = core::array::from_fn(|_| signed(words.next().unwrap_or_default()));
        if matches!(self.option, 1 | 5 | 9)
            || (has_final_layout && matches!(self.option, 2 | 6 | 10))
        {
            result.normal = Some(core::array::from_fn(|_| {
                signed(words.next().unwrap_or_default())
            }));
        }
        result
    }
}
