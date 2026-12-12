// SPDX-License-Identifier: MPL-2.0
//! Mode 5 stable-width schedules. Slot zero fetches horizontal scroll.

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Width {
    H32,
    H40,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Line {
    Active,
    Inactive,
    FirstBlank,
    LastActive,
    BeforePrefetch,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Access {
    HScroll,
    SpritePattern,
    SpriteAttributes,
    NameA,
    PatternA,
    NameB,
    PatternB,
    External,
    Refresh,
}

impl Width {
    #[must_use]
    pub const fn slot_count(self) -> u16 {
        match self {
            Self::H32 => 171,
            Self::H40 => 210,
        }
    }

    /// Active pixels per line.
    #[must_use]
    pub const fn pixels(self) -> u16 {
        match self {
            Self::H32 => 256,
            Self::H40 => 320,
        }
    }

    pub(crate) const fn schedule_column(self, slot: u16, line: Line) -> Line {
        let switch = match self {
            Self::H40 => 179,
            Self::H32 => 147,
        };
        match line {
            Line::LastActive if slot < switch => Line::Active,
            Line::BeforePrefetch if slot >= switch => Line::Active,
            Line::Active => Line::Active,
            _ => Line::Inactive,
        }
    }
    pub(crate) const fn program(self, line: Line) -> &'static [Slot] {
        let column = match line {
            Line::Inactive | Line::FirstBlank => 0,
            Line::Active => 1,
            Line::LastActive => 2,
            Line::BeforePrefetch => 3,
        };
        match self {
            Self::H32 => &H32_PROGRAM[column],
            Self::H40 => &H40_PROGRAM[column],
        }
    }

    /// Slot ownership for the table row beginning at the horizontal-scroll fetch.
    #[inline]
    #[must_use]
    pub fn access(self, slot: u16, line: Line) -> Option<Access> {
        let active = self.schedule_column(slot, line) == Line::Active;
        let table: &[Access] = match (self, active) {
            (Self::H32, true) => &H32_ACTIVE,
            (Self::H32, false) => &H32_INACTIVE,
            (Self::H40, true) => &H40_ACTIVE,
            (Self::H40, false) => &H40_INACTIVE,
        };
        table.get(usize::from(slot)).copied()
    }

    /// The source bus can prefetch during rendering. Refresh also blocks its successor.
    #[inline]
    #[must_use]
    pub fn dma_source_slot(self, slot: u16, line: Line) -> Option<bool> {
        let current = self.access(slot, line)?;
        // The final slot of either stable schedule is never a refresh.
        Some(
            current != Access::Refresh
                && (slot == 0 || self.access(slot - 1, line)? != Access::Refresh),
        )
    }
}

/// Built once at compile time from the stable-width pattern; slot 0 is `H`.
pub(crate) const fn schedule(width: Width, slot: u16, inactive: bool) -> Access {
    use Access::{
        External, HScroll, NameA, NameB, PatternA, PatternB, Refresh, SpriteAttributes,
        SpritePattern,
    };
    let tail = match width {
        Width::H32 => 141,
        Width::H40 => 173,
    };
    let refresh = slot >= 38 && slot < tail && (slot - 38) % 32 == 0;
    if inactive {
        return if refresh || slot == 6 {
            Refresh
        } else {
            External
        };
    }
    if slot >= tail {
        match (width, slot - tail) {
            (_, 0 | 1) | (Width::H32, 16 | 29) | (Width::H40, 25) => External,
            _ => SpritePattern,
        }
    } else if slot < 5 {
        if slot == 0 { HScroll } else { SpritePattern }
    } else {
        match (slot - 5) % 8 {
            0 => NameA,
            1 if refresh => Refresh,
            1 | 5 if slot < 13 => SpritePattern,
            1 => External,
            2 | 3 => PatternA,
            4 => NameB,
            5 => SpriteAttributes,
            _ => PatternB,
        }
    }
}

const fn table<const N: usize>(width: Width, inactive: bool) -> [Access; N] {
    let mut out = [Access::External; N];
    let mut slot: u16 = 0;
    while slot < width.slot_count() {
        out[slot as usize] = schedule(width, slot, inactive);
        slot += 1;
    }
    out
}

const H32_ACTIVE: [Access; 171] = table(Width::H32, false);
const H32_INACTIVE: [Access; 171] = table(Width::H32, true);
const H40_ACTIVE: [Access; 210] = table(Width::H40, false);
const H40_INACTIVE: [Access; 210] = table(Width::H40, true);

/// A compiled column keeps its tail switch, latch and sprite scan on their
/// original slots. Slot zero itself selects the new line on the scalar path.
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub access: Access,
    pub latch: bool,
    pub scan: bool,
    pub column: Line,
}

const fn program<const N: usize>(w: Width) -> [[Slot; N]; 4] {
    let empty = Slot {
        access: Access::External,
        latch: false,
        scan: false,
        column: Line::Inactive,
    };
    let mut result = [[empty; N]; 4];
    let (tail, cap, hole) = match w {
        Width::H32 => (143, 11, 157),
        Width::H40 => (175, 12, 198),
    };
    let mut index = 0;
    while index < 4 {
        let line = [
            Line::Inactive,
            Line::Active,
            Line::LastActive,
            Line::BeforePrefetch,
        ][index];
        let mut slot = 0u16;
        while slot < w.slot_count() {
            let column = w.schedule_column(slot, line);
            let active = matches!(column, Line::Active);
            result[index][slot as usize] = Slot {
                access: schedule(w, slot, !active),
                latch: slot == 0 || slot == 13 || slot == tail || slot == tail + 6,
                scan: active && slot != hole && (slot < cap || slot >= tail + 6),
                column,
            };
            slot += 1;
        }
        index += 1;
    }
    result
}
static H32_PROGRAM: [[Slot; 171]; 4] = program(Width::H32);
static H40_PROGRAM: [[Slot; 210]; 4] = program(Width::H40);
