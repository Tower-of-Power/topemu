// SPDX-License-Identifier: MPL-2.0
//! AMD-style command state on MaxFlash, SIC! and The!Cart (quirks 7–8).
//!
//! Commands use physical chip addresses. Every die owns an independent
//! command phase and erase deadline. Only real reads toggle status. See
//! U-3358 and U-3359 for the timing and The!Cart profile choices.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    vec,
    vec::Vec,
};

use top_state::{Pod, StateError};

use super::{
    Scheme,
    state::{self, StateBytes},
};

const CPU_TICKS: u64 = 90;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlashDeltaError {
    Malformed,
    IdentityMismatch,
    Version(u16),
    NoFlash,
}

impl core::fmt::Display for FlashDeltaError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(out, "A8 flash delta: {self:?}")
    }
}

impl core::error::Error for FlashDeltaError {}

/// Changed physical sectors of a mounted flash image, in offset order.
/// Cut snapshots share the sector data until a later program changes it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FlashDelta {
    sectors: BTreeMap<usize, Arc<[u8]>>,
    revision: u64,
}

impl FlashDelta {
    pub const VERSION: u16 = 1;

    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    #[must_use]
    pub fn sectors(&self) -> impl Iterator<Item = (usize, &[u8])> + '_ {
        self.sectors
            .iter()
            .map(|(&offset, bytes)| (offset, bytes.as_ref()))
    }

    /// The caller supplies the original, resolved payload's SHA-256 digest.
    /// The scheme binds the format to the mounted flash geometry.
    fn encode(&self, digest: &[u8; 32], scheme: Scheme) -> Vec<u8> {
        let mut out = b"A8FD".to_vec();
        out.extend_from_slice(&Self::VERSION.to_le_bytes());
        out.extend_from_slice(digest);
        out.extend_from_slice(&scheme.cart_type().to_le_bytes());
        out.extend_from_slice(&self.revision.to_le_bytes());
        out.extend_from_slice(&word(self.sectors.len()).to_le_bytes());
        for (offset, bytes) in self.sectors() {
            out.extend_from_slice(&word(offset).to_le_bytes());
            out.extend_from_slice(&word(bytes.len()).to_le_bytes());
            out.extend_from_slice(&top_state::xxh64(0, bytes).to_le_bytes());
            out.extend_from_slice(bytes);
        }
        out
    }

    fn decode(
        mut input: &[u8],
        digest: &[u8; 32],
        scheme: Scheme,
        profile: Profile,
    ) -> Result<Self, FlashDeltaError> {
        if take(&mut input)? != *b"A8FD" {
            return Err(FlashDeltaError::Malformed);
        }
        let version = u16::from_le_bytes(take(&mut input)?);
        if version != Self::VERSION {
            return Err(FlashDeltaError::Version(version));
        }
        if take(&mut input)? != *digest
            || u32::from_le_bytes(take(&mut input)?) != scheme.cart_type()
        {
            return Err(FlashDeltaError::IdentityMismatch);
        }
        let revision = u64::from_le_bytes(take(&mut input)?);
        let count = u32::from_le_bytes(take(&mut input)?);
        let mut sectors = BTreeMap::new();
        let mut previous = None;
        for _ in 0..count {
            let offset = index(take(&mut input)?);
            let len = index(take(&mut input)?);
            let checksum = u64::from_le_bytes(take(&mut input)?);
            if previous >= Some(offset)
                || offset >= scheme.geometry().bytes
                || profile.sector(offset) != (offset, len)
            {
                return Err(FlashDeltaError::Malformed);
            }
            let (bytes, rest) = input
                .split_at_checked(len)
                .ok_or(FlashDeltaError::Malformed)?;
            if top_state::xxh64(0, bytes) != checksum {
                return Err(FlashDeltaError::Malformed);
            }
            sectors.insert(offset, bytes.into());
            previous = Some(offset);
            input = rest;
        }
        if !input.is_empty() || (revision == 0 && !sectors.is_empty()) {
            return Err(FlashDeltaError::Malformed);
        }
        Ok(Self { sectors, revision })
    }
}

fn word(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn index(bytes: [u8; 4]) -> usize {
    u32::from_le_bytes(bytes) as usize
}

fn take<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], FlashDeltaError> {
    top_state::Get::get(input).map_err(|_| FlashDeltaError::Malformed)
}

#[derive(Clone, Copy, Debug)]
enum Profile {
    F010,
    F010B,
    F002BT,
    F040B,
    TheCart(usize),
}

impl Profile {
    const fn chip_size(self) -> usize {
        match self {
            Self::F010 | Self::F010B => 0x2_0000,
            Self::F002BT => 0x4_0000,
            Self::F040B => 0x8_0000,
            Self::TheCart(size) => size,
        }
    }

    const fn device_id(self) -> u8 {
        match self {
            Self::F010 | Self::F010B => 0x20,
            Self::F002BT => 0xb0,
            Self::F040B => 0xa4,
            Self::TheCart(_) => 0x7e,
        }
    }

    const fn unlock(self) -> (usize, usize, usize) {
        match self {
            Self::F010 => (0x7fff, 0x5555, 0x2aaa),
            _ => (0x07ff, 0x0555, 0x02aa),
        }
    }

    const fn window_ticks(self) -> u64 {
        CPU_TICKS
            * match self {
                Self::F010 | Self::F010B => 89,
                _ => 143,
            }
    }

    fn sector(self, offset: usize) -> (usize, usize) {
        let size = match self {
            Self::F010 | Self::F010B => 0x4000,
            Self::F002BT => match offset {
                0..0x3_0000 => 0x1_0000,
                0x3_0000..0x3_8000 => 0x8000,
                0x3_8000..0x3_c000 => 0x2000,
                _ => 0x4000,
            },
            Self::F040B => 0x1_0000,
            Self::TheCart(_) => 0x2_0000,
        };
        (offset & !(size - 1), size)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Idle = 0,
    Unlock = 1,
    Command = 2,
    Program = 3,
    Erase = 4,
    EraseUnlock = 5,
    EraseCommand = 6,
}

#[derive(Clone, Debug, Default)]
struct Die {
    phase: Phase,
    id: bool,
    toggle: bool,
    deadline: Option<u64>,
    pending: BTreeSet<usize>,
}

#[derive(Clone, Debug)]
pub(super) struct Flash {
    profile: Profile,
    dies: Vec<Die>,
    pub(super) delta: FlashDelta,
}

impl Flash {
    pub(super) fn new(scheme: Scheme) -> Option<Self> {
        use Scheme::{
            MaxFlash128, MaxFlash1024First, MaxFlash1024Last, Sic128, Sic256, Sic512, TheCart32,
            TheCart64, TheCart128,
        };
        let profile = match scheme {
            MaxFlash128 => Profile::F010,
            Sic128 => Profile::F010B,
            Sic256 => Profile::F002BT,
            MaxFlash1024First | MaxFlash1024Last | Sic512 => Profile::F040B,
            TheCart32 | TheCart64 | TheCart128 => Profile::TheCart(scheme.geometry().bytes),
            _ => return None,
        };
        Some(Self {
            profile,
            dies: vec![Die::default(); scheme.geometry().bytes / profile.chip_size()],
            delta: FlashDelta::default(),
        })
    }

    pub(super) fn encode_delta(&self, digest: &[u8; 32], scheme: Scheme) -> Vec<u8> {
        self.delta.encode(digest, scheme)
    }

    pub(super) fn load_delta(
        &mut self,
        input: &[u8],
        digest: &[u8; 32],
        scheme: Scheme,
    ) -> Result<(), FlashDeltaError> {
        self.delta = FlashDelta::decode(input, digest, scheme, self.profile)?;
        Ok(())
    }

    pub(super) fn advance(&mut self, now: u64) {
        for die in &mut self.dies {
            if die.deadline.is_some_and(|end| now >= end) {
                for offset in core::mem::take(&mut die.pending) {
                    let (_, len) = self.profile.sector(offset);
                    self.delta.sectors.insert(offset, vec![0xff; len].into());
                }
                die.deadline = None;
                die.toggle = false;
                self.delta.revision = self.delta.revision.saturating_add(1);
            }
        }
    }

    fn byte(&self, rom: &[u8], address: usize) -> u8 {
        let (offset, _) = self.profile.sector(address);
        self.delta
            .sectors
            .get(&offset)
            .map_or(rom[address], |block| block[address - offset])
    }

    pub(super) fn peek(&self, rom: &[u8], address: usize) -> u8 {
        let die = &self.dies[address / self.profile.chip_size()];
        if die.deadline.is_some() {
            return (self.byte(rom, address) & !0x44) | if die.toggle { 0x44 } else { 0 };
        }
        if die.id {
            return match address & 0xff {
                0 => 1,
                1 => self.profile.device_id(),
                _ => 0,
            };
        }
        self.byte(rom, address)
    }

    pub(super) fn read(&mut self, rom: &[u8], address: usize) -> u8 {
        let byte = self.peek(rom, address);
        let die = &mut self.dies[address / self.profile.chip_size()];
        if die.deadline.is_some() {
            die.toggle = !die.toggle;
        }
        byte
    }

    pub(super) fn write(&mut self, rom: &[u8], address: usize, value: u8, now: u64) {
        let chip_size = self.profile.chip_size();
        let die = &mut self.dies[address / chip_size];
        let (mask, first, second) = self.profile.unlock();
        let addr = address & mask;
        let (offset, len) = self.profile.sector(address);
        if die.deadline.is_some() {
            if value == 0x30 {
                die.pending.insert(offset);
                die.deadline = Some(now.saturating_add(self.profile.window_ticks()));
            }
            return;
        }
        let phase = core::mem::take(&mut die.phase);
        match (phase, addr, value) {
            (Phase::Idle, _, 0xf0) => die.id = false,
            (Phase::Idle, a, 0xaa) if a == first => die.phase = Phase::Unlock,
            (Phase::Unlock, a, 0x55) if a == second => die.phase = Phase::Command,
            (Phase::Command, a, 0x90) if a == first => die.id = true,
            (Phase::Command, a, 0xa0) if a == first => die.phase = Phase::Program,
            (Phase::Command, a, 0x80) if a == first => die.phase = Phase::Erase,
            (Phase::Program, _, _) => {
                let block = self
                    .delta
                    .sectors
                    .entry(offset)
                    .or_insert_with(|| rom[offset..offset + len].into());
                Arc::make_mut(block)[address - offset] &= value;
                die.id = false;
                self.delta.revision = self.delta.revision.saturating_add(1);
            }
            (Phase::Erase, a, 0xaa) if a == first => die.phase = Phase::EraseUnlock,
            (Phase::EraseUnlock, a, 0x55) if a == second => die.phase = Phase::EraseCommand,
            (Phase::EraseCommand, _, 0x30) => {
                die.id = false;
                die.pending.insert(offset);
                die.deadline = Some(now.saturating_add(self.profile.window_ticks()));
            }
            (Phase::EraseCommand, a, 0x10) if a == first => {
                die.id = false;
                let start = address & !(chip_size - 1);
                let mut offset = start;
                while offset < start + chip_size {
                    let (_, len) = self.profile.sector(offset);
                    self.delta.sectors.insert(offset, vec![0xff; len].into());
                    offset += len;
                }
                self.delta.revision = self.delta.revision.saturating_add(1);
            }
            _ => {}
        }
    }

    pub(super) fn save(&self, out: &mut StateBytes, digest: &[u8; 32], scheme: Scheme) {
        for die in &self.dies {
            die.phase.put(out);
            die.id.put(out);
            die.toggle.put(out);
            die.deadline.put(out);
            state::put_len(die.pending.len(), out);
            for &offset in &die.pending {
                state::put_len(offset, out);
            }
        }
        // Last in the cartridge record; its own framing consumes the tail.
        out.0.extend(self.encode_delta(digest, scheme));
    }

    pub(super) fn load(
        &mut self,
        input: &mut &[u8],
        digest: &[u8; 32],
        scheme: Scheme,
        cut: u64,
    ) -> Result<(), StateError> {
        let chip_size = self.profile.chip_size();
        for (index, die) in self.dies.iter_mut().enumerate() {
            die.phase = state::get(input)?;
            die.id = state::get(input)?;
            die.toggle = state::get(input)?;
            die.deadline = state::get(input)?;
            let count = state::get_len(input)?;
            if count > chip_size / 0x2000
                || die.deadline.is_some() != (count != 0)
                || die.deadline.is_some_and(|end| {
                    end < cut
                        || end - cut > self.profile.window_ticks()
                        || die.phase != Phase::Idle
                        || die.id
                })
                || (die.deadline.is_none() && die.toggle)
            {
                return Err(StateError::InvalidScalar);
            }
            die.pending.clear();
            let mut previous = None;
            for _ in 0..count {
                let offset = state::get_len(input)?;
                if offset / chip_size != index
                    || self.profile.sector(offset).0 != offset
                    || previous >= Some(offset)
                {
                    return Err(StateError::InvalidScalar);
                }
                die.pending.insert(offset);
                previous = Some(offset);
            }
        }
        self.load_delta(core::mem::take(input), digest, scheme)
            .map_err(|error| {
                if error == FlashDeltaError::IdentityMismatch {
                    StateError::Identity
                } else {
                    StateError::InvalidScalar
                }
            })
    }

    pub(super) fn reset(&mut self) {
        self.dies.fill(Die::default());
    }
}
