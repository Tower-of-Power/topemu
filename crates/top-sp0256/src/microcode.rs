// SPDX-License-Identifier: MPL-2.0
//! Which registers an instruction touches and how wide each field is
//! (lib.rs instruction table and notes 2 to 4).

use top_state::Pod;

pub(crate) const A: usize = 0;
pub(crate) const P: usize = 1;
pub(crate) const AI: usize = 14;
pub(crate) const PI: usize = 15;

const SOURCE: u16 = 1 << A | 1 << P;
const LEVEL: u16 = 1 << A;
const STEPS: u16 = 1 << AI | 1 << PI;
const STAGES_1_TO_3: u16 = 0x00fc;
const STAGES_4_TO_5: u16 = 0x0f00;
const STAGE_6: u16 = 0x3000;
const F_1_TO_3: u16 = 0x00a8;
const F_4_TO_5: u16 = 0x0a00;
const F_6: u16 = 0x2000;

/// Mode bit: the wide bit map.
pub(crate) const MODE_PRECISE: u8 = 1;
/// Mode bit: twelve poles.
pub(crate) const MODE_TWELVE: u8 = 2;

/// Width and lowest register bit of a field.
type Field = (u8, u8);

const LOAD_NARROW: [Field; 16] = [
    (6, 2),
    (8, 0),
    (3, 4),
    (5, 3),
    (3, 4),
    (5, 3),
    (3, 4),
    (5, 3),
    (4, 3),
    (6, 2),
    (7, 1),
    (6, 2),
    (8, 0),
    (8, 0),
    (5, 0),
    (5, 0),
];
const LOAD_WIDE: [Field; 16] = [
    (6, 2),
    (8, 0),
    (6, 1),
    (6, 2),
    (6, 1),
    (6, 2),
    (6, 1),
    (6, 2),
    (6, 1),
    (7, 1),
    (8, 0),
    (8, 0),
    (8, 0),
    (8, 0),
    (5, 0),
    (5, 0),
];
const ADD_NARROW: [Field; 16] = [
    (4, 2),
    (5, 0),
    (3, 4),
    (3, 3),
    (3, 4),
    (3, 3),
    (3, 4),
    (3, 3),
    (3, 3),
    (4, 2),
    (4, 1),
    (4, 2),
    (5, 0),
    (5, 0),
    (5, 0),
    (5, 0),
];
const ADD_WIDE: [Field; 16] = [
    (4, 2),
    (5, 0),
    (4, 1),
    (4, 2),
    (4, 1),
    (4, 2),
    (4, 1),
    (4, 2),
    (4, 1),
    (5, 1),
    (5, 0),
    (5, 0),
    (5, 0),
    (5, 0),
    (5, 0),
    (5, 0),
];

/// The registers a chain of instructions updates, one bit per register.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub(crate) struct Update {
    /// Replaced; missing low bits become zero.
    #[id(1)]
    pub load: u16,
    /// High bits replaced; low bits kept.
    #[id(2)]
    pub insert: u16,
    /// Added to.
    #[id(3)]
    pub add: u16,
    /// Set to zero before the data arrives.
    #[id(4)]
    pub clear: u16,
    /// Loaded at eight bits whatever the bit map says.
    #[id(5)]
    pub full: u16,
}

impl Update {
    pub const NONE: Self = Self {
        load: 0,
        insert: 0,
        add: 0,
        clear: 0,
        full: 0,
    };

    /// The update of a parameter instruction (ops 2 to 12 and 15).
    pub fn of(op: u8, mode: u8) -> Self {
        let twelve = mode & MODE_TWELVE != 0;
        let last = |mask: u16| if twelve { mask } else { 0 };
        let mut update = Self::NONE;
        match op {
            2 => {
                update.load = SOURCE | STAGES_4_TO_5 | last(STAGE_6);
                update.clear = STAGES_1_TO_3 | STEPS;
            }
            3 => {
                update.load = SOURCE | STAGES_1_TO_3 | STAGES_4_TO_5 | last(STAGE_6);
                update.clear = STEPS;
            }
            4 => update.load = SOURCE | STAGES_1_TO_3 | STAGES_4_TO_5 | last(STAGE_6) | STEPS,
            5 | 10 | 12 => {
                update.load = match op {
                    5 => LEVEL,
                    10 => SOURCE,
                    _ => LEVEL | STEPS,
                };
                update.insert = F_1_TO_3;
                update.clear = if op == 12 { 0 } else { STEPS };
            }
            6 => {
                update.load = LEVEL;
                update.insert = F_4_TO_5 | last(F_6);
                update.clear = STEPS;
            }
            7 => {
                update.load = SOURCE;
                update.clear = STEPS;
            }
            8 => {
                update.load = !STEPS | last(STEPS);
                update.full = u16::MAX;
                update.clear = STEPS;
            }
            9 => {
                update.add = SOURCE | STAGES_1_TO_3 | STAGES_4_TO_5 | last(STAGE_6);
                update.clear = STEPS;
            }
            11 => {
                update.add = SOURCE | STAGES_4_TO_5 | last(STAGE_6);
                update.clear = STEPS;
            }
            _ => update.clear = u16::MAX,
        }
        if !twelve && !matches!(op, 7 | 8) {
            update.clear |= STAGE_6;
        }
        update
    }

    /// Adds a later instruction of the same chain.
    pub fn join(&mut self, next: Self) {
        self.load |= next.load;
        self.insert |= next.insert;
        self.add |= next.add;
        self.clear |= next.clear;
        self.full |= next.full;
    }

    fn data(&self) -> u16 {
        self.load | self.insert | self.add
    }

    /// Clears what the chain clears and brings no data for.
    pub fn apply_clear(&self, registers: &mut [u8; 16]) {
        for (index, register) in registers.iter_mut().enumerate() {
            if self.clear & !self.data() & 1 << index != 0 {
                *register = 0;
            }
        }
    }

    /// The first register at or after `from` that takes data.
    pub fn next(&self, from: u8) -> Option<u8> {
        (from..16).find(|index| self.data() & 1 << index != 0)
    }

    fn field(&self, index: usize, mode: u8) -> Field {
        let bit = 1u16 << index;
        let wide = mode & MODE_PRECISE != 0;
        if self.full & self.load & bit != 0 {
            (8, 0)
        } else if (self.load | self.insert) & bit != 0 {
            if wide {
                LOAD_WIDE[index]
            } else {
                LOAD_NARROW[index]
            }
        } else if wide {
            ADD_WIDE[index]
        } else {
            ADD_NARROW[index]
        }
    }

    /// Bits the register at `index` takes from the stream.
    pub fn width(&self, index: u8, mode: u8) -> u8 {
        self.field(usize::from(index & 15), mode).0
    }

    /// Stores the field `data` in the register at `index`. A load wins over
    /// an insertion and an insertion over an addition when a chain names a
    /// register twice.
    pub fn store(&self, registers: &mut [u8; 16], index: u8, mode: u8, data: u8) {
        let index = usize::from(index & 15);
        let bit = 1u16 << index;
        let (width, shift) = self.field(index, mode);
        let register = &mut registers[index];
        if self.load & bit != 0 {
            *register = data << shift;
        } else if self.insert & bit != 0 {
            let kept = (1u8 << shift) - 1;
            *register = data << shift | *register & kept;
        } else {
            let sign = 1u8 << (width - 1);
            let extended = (data ^ sign).wrapping_sub(sign);
            *register = register.wrapping_add(extended << shift);
        }
    }
}
