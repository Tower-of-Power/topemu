// SPDX-License-Identifier: MPL-2.0
//! Word RAM views, gate-array spec §4. All aliases address one physical store.
use super::gate::{Port, Unknown, merge};
use top_bus::CycleReq;
use top_state::{MemBlock, pod_struct};

#[allow(clippy::struct_excessive_bools)] // Independent gate-array latches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Mode {
    split: bool,
    sub_owner: bool,
    main_bank: bool,
    request: bool,
    priority: u8,
}
pod_struct!(Mode {1 => split: bool, 2 => sub_owner: bool, 3 => main_bank: bool, 4 => request: bool, 5 => priority: u8 => 0..4});

impl Mode {
    pub const POWER: Self = Self {
        split: false,
        sub_owner: false,
        main_bank: false,
        request: false,
        priority: 0,
    };
    pub fn command(&mut self, port: Port, data: u8) {
        match port {
            Port::Main if data & 2 != 0 => self.sub_owner = true,
            Port::Main if self.split => self.request = true,
            Port::Main => (),
            Port::Sub => {
                let ret = data & 1 != 0;
                if ret {
                    self.sub_owner = false;
                }
                if self.main_bank != ret {
                    self.request = false;
                }
                self.main_bank = ret;
                self.split = data & 4 != 0;
                self.priority = data >> 3 & 3;
            }
        }
    }
    pub fn status(self, port: Port) -> u8 {
        let flags = if self.split {
            4 | (u8::from(self.request) << 1) | u8::from(self.main_bank)
        } else if self.sub_owner {
            2
        } else {
            1
        };
        flags
            | if port == Port::Sub {
                self.priority << 3
            } else {
                0
            }
    }
    /// A pending request and latent 2M ownership do not change a stable 1M view.
    pub fn same_view(self, other: Self) -> bool {
        self.split == other.split
            && if self.split {
                self.main_bank == other.main_bank
            } else {
                self.sub_owner == other.sub_owner
            }
    }
    pub fn pending_mode_change(self, data: u32) -> bool {
        self.request && self.split != (data & 4 != 0)
    }
    pub const fn stamp_priority(self) -> u8 {
        self.priority
    }
    pub const fn sub_bank_select(self) -> bool {
        self.main_bank
    }
    pub fn main_blocked(self) -> bool {
        !self.split && self.sub_owner
    }
    /// TVBA can arm a waiting job in 2M. Only Sub ownership permits a beat
    /// (graphics.md G10). Strict mode still stops on the unmeasured latch.
    pub fn can_start_stamp(self, strict: bool) -> bool {
        !self.split && (self.sub_owner || !strict)
    }
    #[allow(clippy::inline_always)] // Keep the board-specialized mask in the grant path.
    #[inline(always)]
    pub fn sub_wait<const PAC: bool>(self, addr: u32) -> bool {
        !self.split
            && !self.sub_owner
            && matches!(crate::mld::sub_address::<PAC>(addr), 0x80000..=0xbffff)
    }
    pub fn access(self, port: Port, req: &CycleReq, ram: &mut MemBlock) -> Result<u16, Unknown> {
        let (physical, dot) = self.mapping(port, req.addr)?;
        if dot {
            return self.dot(req, ram, physical);
        }
        let old = u16::from_be_bytes([ram.bytes()[physical], ram.bytes()[physical + 1]]);
        if req.kind.is_write() {
            assert!(ram.set16(physical, merge(old, req)));
        }
        Ok(old)
    }
    pub(super) fn peek(self, port: Port, address: u32, ram: &MemBlock) -> Option<u8> {
        let (physical, dot) = self.mapping(port, address).ok()?;
        let lane = (address & 1) as usize;
        Some(if dot {
            (ram.bytes()[physical] >> (4 * (1 - lane))) & 15
        } else {
            ram.bytes()[physical + lane]
        })
    }

    fn mapping(self, port: Port, address: u32) -> Result<(usize, bool), Unknown> {
        let address = address as usize;
        let offset = address & 0x3fffe;
        let physical = if self.split {
            let bank = usize::from(self.main_bank != (port == Port::Sub));
            if port == Port::Sub && address & 0x40000 == 0 {
                return Ok((interleave(bank, offset / 2), true));
            }
            let packed = if port == Port::Main && offset >= 0x20000 {
                cell(offset - 0x20000)
            } else {
                offset & 0x1ffff
            };
            interleave(bank, packed)
        } else {
            if port == Port::Sub && address & 0x40000 != 0 {
                return Err(Unknown::Reserved);
            }
            if self.sub_owner != (port == Port::Sub) {
                return Err(Unknown::WordRam);
            }
            offset
        };
        Ok((physical, false))
    }

    /// The physical bytes actually written, even when the new value equals the old byte.
    pub(super) fn written_bytes(
        self,
        port: Port,
        req: &CycleReq,
        old: u16,
    ) -> [Option<(usize, u8)>; 2] {
        let Ok((offset, dot)) = self.mapping(port, req.addr) else {
            return [None; 2]; // An unavailable Main view does not apply the write.
        };
        let merged = merge(old, req);
        let [hi, lo] = merged.to_be_bytes();
        let (upper, lower) = req.strobes();
        if dot {
            let [old_hi, old_lo] = old.to_be_bytes();
            let hi_write = upper && self.dot_writes(hi, old_hi);
            let lo_write = lower && self.dot_writes(lo, old_lo);
            let packed = (if hi_write { hi & 15 } else { old_hi }) << 4
                | if lo_write { lo & 15 } else { old_lo };
            [(hi_write || lo_write).then_some((offset, packed)), None]
        } else {
            [
                upper.then_some((offset, hi)),
                lower.then_some((offset + 1, lo)),
            ]
        }
    }

    fn dot_writes(self, src: u8, dst: u8) -> bool {
        let nibble = src & 15;
        !(self.priority == 1 && dst != 0 || self.priority == 2 && nibble == 0)
    }

    pub fn dma_address(self, address: usize) -> Option<usize> {
        if self.split {
            Some(interleave(usize::from(!self.main_bank), address & 0x1fffe))
        } else {
            self.sub_owner.then_some(address & 0x3fffe)
        }
    }
    fn dot(self, req: &CycleReq, ram: &mut MemBlock, physical: usize) -> Result<u16, Unknown> {
        let packed = ram.bytes()[physical];
        let old = u16::from_be_bytes([packed >> 4, packed & 15]);
        if req.kind.is_write() {
            if self.priority == 3 {
                return Err(Unknown::WordRam);
            }
            let [hi, lo] = merge(old, req).to_be_bytes();
            let dot = |src: u8, dst: u8| {
                let nibble = src & 15;
                if self.dot_writes(src, dst) {
                    nibble
                } else {
                    dst
                }
            };
            assert!(ram.set(physical, dot(hi, packed >> 4) << 4 | dot(lo, packed & 15)));
        }
        Ok(old)
    }
}
fn interleave(bank: usize, p: usize) -> usize {
    (p & !1) * 2 + bank * 2 + (p & 1)
}
fn cell(offset: usize) -> usize {
    let (base, height) = match offset {
        0..0x10000 => (0, 32),
        0x10000..0x18000 => (0x10000, 16),
        0x18000..0x1c000 => (0x18000, 8),
        0x1c000..0x1e000 => (0x1c000, 4),
        _ => (0x1e000, 4),
    };
    let x = offset - base;
    let tile = x / 32;
    base + 256 * (8 * (tile % height) + x % 32 / 4) + 4 * (tile / height) + x % 4
}

/// Timing choices for U-0021/U-0024, in CD oscillator edges. The default
/// refresh window translates the manual's graphics budget into a test profile.
#[derive(Clone, Copy)]
pub struct WordRamProfile {
    pub arbiter_period: u8,
    pub refresh_period: u16,
    pub refresh_busy: u16,
    pub dma_power_word: u16,
}
impl Default for WordRamProfile {
    fn default() -> Self {
        Self {
            arbiter_period: 1,
            refresh_period: 768,
            refresh_busy: 12,
            dma_power_word: 0,
        }
    }
}
impl WordRamProfile {
    pub(super) fn valid(self) -> bool {
        matches!(self.arbiter_period, 1 | 2 | 4)
            && self.refresh_period > self.refresh_busy
            && self.refresh_period % u16::from(self.arbiter_period) == 0
            && self.refresh_busy % u16::from(self.arbiter_period) == 0
    }
    pub(super) fn select(self, edge: u64) -> u64 {
        let period = u64::from(self.arbiter_period);
        let arb = edge.saturating_add(edge.wrapping_neg() & (period - 1));
        arb.saturating_add(
            u64::from(self.refresh_busy).saturating_sub(arb % u64::from(self.refresh_period)),
        )
    }
    pub(super) fn bytes(self) -> [u8; 7] {
        let mut bytes = [0; 7];
        bytes[0] = self.arbiter_period;
        bytes[1..3].copy_from_slice(&self.refresh_period.to_be_bytes());
        bytes[3..5].copy_from_slice(&self.refresh_busy.to_be_bytes());
        bytes[5..7].copy_from_slice(&self.dma_power_word.to_be_bytes());
        bytes
    }
}
