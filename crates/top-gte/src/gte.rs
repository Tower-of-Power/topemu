// SPDX-License-Identifier: MPL-2.0
//! The engine and the arithmetic primitives every command is built from.

use crate::{BEHAVIOUR_REV, Command, Snapshot, flag};
use top_state::StateError;

/// One past the largest value a MAC1 to MAC3 sum may reach: 43 magnitude
/// bits and a sign, spec §2.
const MAC_LIMIT: i64 = 1 << 43;

/// The Geometry Transformation Engine. The board calls the register
/// accessors for the coprocessor moves and [`Gte::command`] for a command
/// word, and charges the returned cycle count to the CPU.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Gte {
    pub(crate) s: Snapshot,
}

impl Default for Gte {
    fn default() -> Self {
        Self::new()
    }
}

impl Gte {
    /// The engine with every register zero.
    #[must_use]
    pub const fn new() -> Self {
        Self { s: Snapshot::RESET }
    }

    /// The canonical state for a board snapshot.
    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.s
    }

    /// Replaces the state with a decoded snapshot. On error the live
    /// engine is untouched.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if the behaviour revision is not this
    /// build's, or if FLAG holds a bit the register cannot hold.
    pub fn restore(&mut self, snapshot: Snapshot) -> Result<(), StateError> {
        if snapshot.revision != BEHAVIOUR_REV
            || snapshot.flag != flag::with_error(snapshot.flag & flag::WRITABLE)
        {
            return Err(StateError::InvalidScalar);
        }
        self.s = snapshot;
        Ok(())
    }

    /// IR1, IR2 and IR3 as a vector.
    pub(crate) const fn ir_vector(&self) -> [i16; 3] {
        [self.s.ir[1], self.s.ir[2], self.s.ir[3]]
    }

    /// Tests a partial sum of MAC1 to MAC3 (`axis` 0 to 2) against the
    /// 44-bit signed range, records the overflow flag and returns the sum
    /// wrapped to 44 bits (spec §2, U-4512).
    pub(crate) fn check44(&mut self, axis: usize, value: i64) -> i64 {
        if value >= MAC_LIMIT {
            self.s.flag |= flag::MAC_POSITIVE[axis];
        } else if value < -MAC_LIMIT {
            self.s.flag |= flag::MAC_NEGATIVE[axis];
        }
        (value << 20) >> 20
    }

    /// `start` plus the dot product of a matrix row and a vector, tested
    /// after every addition.
    pub(crate) fn transform_row(
        &mut self,
        axis: usize,
        start: i64,
        row: [i16; 3],
        vector: [i16; 3],
    ) -> i64 {
        let mut sum = start;
        for (&factor, &component) in row.iter().zip(vector.iter()) {
            sum = self.check44(axis, sum + i64::from(factor) * i64::from(component));
        }
        sum
    }

    /// Stores a sum in MAC1 to MAC3 after the `sf` shift and returns the
    /// stored 32-bit value.
    pub(crate) fn set_mac(&mut self, axis: usize, value: i64, shift: u32) -> i32 {
        let stored = (self.check44(axis, value) >> shift) as i32;
        self.s.mac[axis + 1] = stored;
        stored
    }

    /// Saturates a value for IR1 to IR3 and records the flag. With `lm` the
    /// lower bound is zero (spec §3).
    pub(crate) fn clamp_ir(&mut self, axis: usize, value: i64, lm: bool) -> i16 {
        let low = if lm { 0 } else { -0x8000 };
        let clamped = value.clamp(low, 0x7fff);
        if clamped != value {
            self.s.flag |= flag::IR_SATURATED[axis];
        }
        clamped as i16
    }

    /// Stores a saturated value in IR1 to IR3.
    pub(crate) fn set_ir(&mut self, axis: usize, value: i64, lm: bool) {
        let clamped = self.clamp_ir(axis, value, lm);
        self.s.ir[axis + 1] = clamped;
    }

    /// Stores three sums in MAC1 to MAC3 and their saturated copies in IR1
    /// to IR3.
    pub(crate) fn set_mac_ir(&mut self, values: [i64; 3], command: Command) {
        for (axis, &value) in values.iter().enumerate() {
            let stored = self.set_mac(axis, value, command.shift());
            self.set_ir(axis, i64::from(stored), command.lm);
        }
    }

    /// Stores a result in MAC0 and records a 32-bit overflow.
    pub(crate) fn set_mac0(&mut self, value: i64) {
        if value > i64::from(i32::MAX) {
            self.s.flag |= flag::MAC0_POSITIVE;
        } else if value < i64::from(i32::MIN) {
            self.s.flag |= flag::MAC0_NEGATIVE;
        }
        self.s.mac[0] = value as i32;
    }

    /// Clamps `value` to `low..=high` and sets `bit` in FLAG if it moved.
    pub(crate) fn saturate(&mut self, value: i64, low: i64, high: i64, bit: u32) -> i64 {
        let clamped = value.clamp(low, high);
        if clamped != value {
            self.s.flag |= bit;
        }
        clamped
    }
}
