// SPDX-License-Identifier: MPL-2.0
//! Physical beat requests and board-owned grant timing.

/// Separate fetch, data memory and I/O operation spaces.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Space {
    #[default]
    Fetch,
    Memory,
    Io,
}

/// Width of a physical request.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Width {
    Byte = 1,
    #[default]
    Half = 2,
    Word = 4,
}

impl Width {
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Half => 2,
            Self::Word => 4,
        }
    }
    pub(crate) const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0xff,
            Self::Half => 0xffff,
            Self::Word => u32::MAX,
        }
    }
}

/// Board-selected native width for a logical word read or write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WordBus {
    Split16,
    Native32,
}

/// Configuration pins sampled by the CPU. Data and waits enter via the
/// request/grant/effect interface, so a board can suspend without calling
/// a side-effecting device again. Queries must have no side effects.
pub trait Bus {
    fn word_bus(&self, space: Space, address: u32, write: bool) -> WordBus;

    fn cache_enabled(&self) -> bool {
        true
    }
}

/// CAXI keeps the physical resource locked from the first read grant until
/// the last write beat. On a coordinated reset the board releases the lock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Lock {
    #[default]
    None,
    Held,
    Release,
}

/// One ordered little-endian beat. A split word carries the same logical
/// address and width on both beats and consecutive request sequences.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Beat {
    pub sequence: u64,
    pub instruction_pc: u32,
    pub space: Space,
    pub address: u32,
    pub width: Width,
    pub logical_address: u32,
    pub logical_width: Width,
    /// Little-endian write payload in the low bits, or `None` on a read.
    pub write: Option<u32>,
    pub lock: Lock,
}

/// A posted beat and the board's opaque receipt for its grant.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Grant {
    pub beat: Beat,
    pub token: u64,
}

/// Result delivered at the effect edge, after the device access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusResult {
    Read(u32),
    Written,
}

/// CPU-side view of a beat at a cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusState {
    Request(Beat),
    Granted(Grant),
    Applied(Grant, BusResult),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Use {
    #[default]
    First,
    Tail,
    FillFirst,
    FillTail,
    Load,
    Store,
    CaxiRead,
    CaxiWrite,
    StringSource,
    StringDestination,
    StringWrite,
    CacheRead,
    CacheWrite,
    Fatal,
}

impl Use {
    pub(crate) const fn space(self) -> Space {
        match self {
            Self::First | Self::Tail | Self::FillFirst | Self::FillTail => Space::Fetch,
            _ => Space::Memory,
        }
    }

    pub(crate) const fn write(self) -> bool {
        matches!(
            self,
            Self::Store | Self::CaxiWrite | Self::StringWrite | Self::CacheWrite | Self::Fatal
        )
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Transfer {
    pub use_: Use,
    pub address: u32,
    pub space: Space,
    pub width: Width,
    pub split: bool,
    pub high: bool,
    pub clocks: u8,
    pub next_clocks: u8,
    pub sequence: u64,
    pub payload: u32,
    pub low: u16,
    pub announced: bool,
    pub grant: Option<u64>,
    pub delivered: Option<u32>,
}

impl Transfer {
    pub(crate) fn new(
        use_: Use,
        address: u32,
        width: Width,
        split: bool,
        clocks: u8,
        next_clocks: u8,
        payload: u32,
    ) -> Self {
        Self {
            use_,
            address,
            width,
            split,
            clocks,
            next_clocks,
            payload,
            space: use_.space(),
            ..Self::default()
        }
    }

    pub(crate) fn beat(self, pc: u32) -> Beat {
        let width = if self.split { Width::Half } else { self.width };
        let write = self.use_.write().then(|| {
            let shift = if self.high { 16 } else { 0 };
            (self.payload >> shift) & width.mask()
        });
        let lock = match self.use_ {
            Use::CaxiRead => Lock::Held,
            Use::CaxiWrite if self.split && !self.high => Lock::Held,
            Use::CaxiWrite => Lock::Release,
            _ => Lock::None,
        };
        Beat {
            sequence: self.sequence,
            instruction_pc: pc,
            space: self.space,
            address: self.address.wrapping_add(if self.high { 2 } else { 0 }),
            width,
            logical_address: self.address,
            logical_width: self.width,
            write,
            lock,
        }
    }

    pub(crate) fn state(self, pc: u32) -> Option<BusState> {
        if !self.announced {
            return None;
        }
        let beat = self.beat(pc);
        let Some(token) = self.grant else {
            return Some(BusState::Request(beat));
        };
        let grant = Grant { beat, token };
        Some(self.delivered.map_or(BusState::Granted(grant), |data| {
            let result = if self.use_.write() {
                BusResult::Written
            } else {
                BusResult::Read(data)
            };
            BusState::Applied(grant, result)
        }))
    }
}
