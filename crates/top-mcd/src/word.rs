// SPDX-License-Identifier: MPL-2.0
//! Word RAM: the gate array's shared 256 KiB store in 2M and 1M views.
//!
//! # Used in
//!
//! Mega Drive / Genesis with a Mega CD (Sega CD) attachment, both boot modes.
//! Ownership mode bits, arbitration and interrupt delivery are owned by
//! `crate::gate`; this module owns the storage mapping itself. All
//! aliases address one physical store; mode changes re-express the same
//! bytes.
//!
//! # Overview
//!
//! One 256 KiB byte store is indexed in 2M order. In 1M, bank 0 is the even
//! 16-bit words of the 2M view and bank 1 the odd words: for bank `b` and
//! packed byte offset `p`, the underlying byte index is
//! `4*floor(p/2) + 2*b + (p mod 2)`. The Sub dot-image aperture packs one
//! nibble per CPU byte into the packed bank, and the Main cell aperture at
//! B+`$220000` presents the same bank cell-ordered. Priority bits PM1:PM0
//! apply only to dot-image writes, never to packed CPU writes.
//!
//! # Register / port map
//!
//! ```text
//! Mode bits   Memory-mode register (gate.rs): MODE, DMNA, RET, PM1:PM0
//! 2M Main     B+$200000-$3FFFFF, linear 256 KiB when Main owns it
//! 2M Sub      $080000-$0BFFFF, linear 256 KiB when Sub owns it
//! 1M packed   Main B+$200000-$21FFFF; Sub $0C0000-$0DFFFF, 128 KiB bank
//! 1M dot      Sub $080000-$0BFFFF, one nibble per CPU byte
//! 1M cell     Main B+$220000-$23FFFF, cell-ordered alias of the Main bank
//! ```
//!
//! # Behaviour and quirks
//!
//! The mapping, ownership-transfer stable states, cell permutation and
//! priority table below are the Word RAM section of the gate-array contract;
//! confidence tags are per row.
//!
//! ### 4. Word RAM
//!
//! Use one 256 KiB byte store indexed in 2M order. In 1M, bank 0 is the even
//! 16-bit words of the 2M view and bank 1 is the odd words. For bank `b`
//! and packed byte offset `p`, the underlying byte index is
//! `4 × floor(p/2) + 2 × b + (p mod 2)`. Mode changes re-express the same
//! physical bytes. (H pp. 6, 14, 17–19 `official` for the two banks and
//! views; K 383–442 `single-source` for interleave and packed/expanded
//! ordering.)
//!
//! ```text
//! | Mode / Write | Stable mapping and readback | Evidence |
//! | 2M, Main writes DMNA=1 | Give both banks to Sub. Both ports read DMNA=1, RET=0 when complete. Main DMNA=0 has no 2M ownership effect. | H pp. 23–25, 57 `official`; K 574–633, 729–750 `single-source` |
//! | 2M, Sub writes RET=1 | Give both banks to Main. Both ports read DMNA=0, RET=1 when complete. RET=0 leaves the 2M owner alone. | H pp. 23–25, 57 `official`; K 729–750 `single-source` |
//! | 1M, Main writes DMNA=0 | Set request status (DMNA reads one). The current banks remain selected while awaiting Sub. DMNA=1 does not request or complete a 1M bank swap. | H pp. 24–25, 57 `official`; K 665–690 `single-source` |
//! | 1M, Sub writes RET=0 or 1 | Main receives bank numbered RET, Sub receives its complement. An actual RET change clears the request. Rewriting the same RET leaves the pending request asserted. A Sub selection change can occur without a Main request. | H main-side p. 57 `official`; K 383–442, 665–690 `single-source` |
//! | Crossing modes | Sub writes MODE (0 for 2M, 1 for 1M). Track the 2M owner separately from the visible 1M bank. Main DMNA=1 and Sub RET=1 can change the latent 2M owner in 1M; leaving 1M with RET=0 can therefore select the previously latched Sub owner. See §10 for transitions where readback still needs a trace. | K 695–750 `single-source` for asserted cases; J `wordram.rs:119–181`, M `ASIC.vhd:336–375` `consensus` for separate state |
//! ```
//!
//! In 2M, the owner sees an ordinary linear 256 KiB window (Main B+`$200000`,
//! Sub `$080000`). Main non-owner reads must not expose owned RAM and writes
//! must not modify it. On Sub, an attempted 2M write under Main ownership holds
//! the bus transaction until ownership is granted, then completes. Sega
//! describes a Sub access hang; Krikzz's write probe verifies that a Main
//! transfer can release it. G and M apply the wait to reads and writes.
//! The exact blocked read sample, and reset or halt during this stall, require
//! capture. (H pp. 24–25 `official`; K 456–465 `single-source` for write;
//! G `scd.c:76–112`, M `ASIC.vhd:1746–1766,1893–1913` `consensus`
//! for the wait model, with A/J divergence for reads in §10.)
//!
//! In 1M each CPU sees a packed 128 KiB bank. Main reads/writes that bank
//! linearly at B+`$200000–$21FFFF`; Sub uses `$0C0000–$0DFFFF`.
//! Sub also accesses it at `$080000–$0BFFFF` as one nibble per CPU byte.
//! For dot offset `d`, use packed byte `floor(d/2)` and its high nibble
//! when `d` is even, low nibble when odd. A read puts the nibble in
//! the addressed byte's low four bits, with its upper bits zero. A
//! write uses the corresponding low nibble of each enabled CPU lane.
//! For example, packed `$ABCD` yields successive dot words `$0A0B` and
//! `$0C0D`. (H pp. 14, 23 `official`; K 383–442 `single-source`.)
//!
//! The other half of Main's 1M window, B+`$220000–$23FFFF`, presents a
//! cell-ordered alias of the same Main bank. Each region has 64 cells across
//! and 8×8 pixels per cell at 4 bpp. Its packed backing is a raster of 256
//! bytes per scanline. Use the following mapping in either direction of bus
//! access, preserving the byte lane. (H pp. 16–19 `official`; K 445–498
//! `single-source` for the complete read permutation. G `gfx.c:313–357`,
//! J `wordram.rs:445–457` and A `bus-external.cpp:22–35` implement the same
//! byte map; an independent compare of all 131,072 aperture bytes against
//! those three, and of every K cell-window word, matched. G `gfx.c:252–297`
//! and A `bus-external.cpp:63–85` apply it on writes.)
//!
//! ```text
//! | Main offset from B | Packed bank base | Height in cells |
//! | `$220000–$22FFFF` | `$00000` | 32 |
//! | `$230000–$237FFF` | `$10000` | 16 |
//! | `$238000–$23BFFF` | `$18000` | 8 |
//! | `$23C000–$23DFFF` | `$1C000` | 4 |
//! | `$23E000–$23FFFF` | `$1E000` | 4 |
//! ```
//!
//! For byte displacement `x` from the row's aperture start, number its cell
//! `floor(x/32)`. The cells in the aperture run down each column first. Cell X is the
//! quotient by the region's height in cells. Cell Y is the remainder. The cell-local scanline is
//! `floor((x mod 32)/4)`. The packed offset is the row's bank base
//! plus `256 × (8 × cell Y + cell-local scanline) + 4 × cell X + (x mod 4)`.
//! For example the cell aperture's first byte on its second scanline
//! (`x=4`) is packed displacement `$100`. (H pp. 16–19 `official`;
//! K 471–498 `single-source`.)
//!
//! The Sub dot write compares each supplied nibble independently. The
//! priority bits never affect packed CPU writes in 1M or ordinary CPU
//! writes in 2M. (H p. 23 `official`; K 501–562 `single-source`.)
//!
//! ```text
//! | PM1:PM0 | Effect on one enabled dot nibble | Evidence |
//! | 00 | Store the source. | H p. 23 `official`; K 509–526 `single-source` |
//! | 01 | Underwrite. Store only if the existing destination nibble is zero. | H p. 23 `official`; K 509–516 `single-source` |
//! | 10 | Overwrite. Store only if the source nibble is nonzero. | H p. 23 `official`; K 519–526 `single-source` |
//! | 11 | Reserved by Sega. Observable dot-write result still needs a hardware test. | H p. 23 `official`; A `bus-internal.cpp:71–89`, J `wordram.rs:37–65,345–368` conflict; §10 |
//! ```
//!
//!
//! # Known unknowns
//!
//! - U-0021 — blocked-read sampling, 1M transition edge and latent state, PM=`11` result.
//! - U-0024 — refresh interval/phase while a transfer or graphics job contends for the store.
//!
//! # References
//!
//! 1. **H** — Sega Mega-CD Hardware Manual v1.0, pp. 6, 14, 17-19, 23-25, 57 (full citation in `crate::gate` References); `official` for banks/views and priority modes 0-2.
//! 2. **K** — mcd-verificator at `b1a4194`, lines cited in the notes; `single-source` for interleave, cell permutation and stable ownership states.
//! 3. **G/J/A/M** — Genesis Plus GX `gfx.c`, jgenesis `wordram.rs`, ares `bus-external.cpp`, `MegaCD_MiSTer` `ASIC.vhd` (pinned commits in `crate::gate` References).
use super::gate::{Port, Unknown, merge};
use top_bus::{
    CycleReq,
    observe::mcd::{WordLane, WordView},
};
use top_state::{MemBlock, pod_struct};

#[allow(clippy::struct_excessive_bools)] // Independent gate-array latches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Mode {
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
    /// (`crates/top-mcd/src/graphics.rs` G10). Strict mode still stops on the unmeasured latch.
    pub fn can_start_stamp(self, strict: bool) -> bool {
        !self.split && (self.sub_owner || !strict)
    }
    /// `address` is already folded by the board's Sub address decoder.
    #[allow(clippy::inline_always)] // Keep the board-specialized mask in the grant path.
    #[inline(always)]
    pub fn sub_wait(self, address: u32) -> bool {
        !self.split && !self.sub_owner && matches!(address, 0x80000..=0xbffff)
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
    pub fn peek(self, port: Port, address: u32, ram: &MemBlock) -> Option<u8> {
        let (physical, dot) = self.mapping(port, address).ok()?;
        let lane = (address & 1) as usize;
        Some(if dot {
            (ram.bytes()[physical] >> (4 * (1 - lane))) & 15
        } else {
            ram.bytes()[physical + lane]
        })
    }

    /// Debugger use only: physical offset of a byte the port reaches now. The
    /// packed-pixel view has none, as each of its bytes is half a stored one.
    pub fn physical_byte(self, port: Port, address: u32) -> Option<usize> {
        let (physical, dot) = self.mapping(port, address).ok()?;
        (!dot).then_some(physical + (address & 1) as usize)
    }

    /// Debugger use only: the stored byte behind one lane of a view that
    /// software can select. `bank` is the 1M bank wired to this port, `None`
    /// the 2M view. The live latches take no part. A dot lane names the byte
    /// that holds its nibble.
    pub fn selectable(port: Port, bank: Option<bool>, address: u32) -> Option<usize> {
        let sub = port == Port::Sub;
        let mode = Self {
            split: bank.is_some(),
            sub_owner: sub,
            main_bank: bank.unwrap_or(false) != sub,
            ..Self::POWER
        };
        let (physical, dot) = mode.mapping(port, address).ok()?;
        Some(if dot {
            physical
        } else {
            physical + (address & 1) as usize
        })
    }

    /// Side-effect-free read of the lower 128 KiB Main-CPU Word RAM window
    /// (`$200000..$21FFFF`) in native guest byte order.
    ///
    /// In 2M mode (`!self.split`), reads physical bytes `0..0x20000` regardless
    /// of whether Main or Sub currently owns 2M RAM (binding RA contract for
    /// `U-0083`). In 1M mode (`self.split`), reads the active 128 KiB bank
    /// assigned to Main (`self.main_bank`).
    pub fn peek_main_window(self, offset: u32, ram: &MemBlock) -> Option<u8> {
        if offset >= 0x2_0000 {
            return None;
        }
        let offset = offset as usize;
        let physical = if self.split {
            let bank = usize::from(self.main_bank);
            let word = offset & 0x1_fffe;
            interleave(bank, word) + (offset & 1)
        } else {
            offset
        };
        ram.bytes().get(physical).copied()
    }

    fn mapping(self, port: Port, address: u32) -> Result<(usize, bool), Unknown> {
        let address = address as usize;
        let offset = address & 0x3fffe;
        let physical = if let Some(selected) = self.bank(port) {
            let bank = usize::from(selected);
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

    /// The bank wired to this port, or neither bank separately in 2M.
    pub fn bank(self, port: Port) -> Option<u8> {
        self.split
            .then_some(u8::from(self.main_bank != (port == Port::Sub)))
    }

    /// Resolve the selected lanes with the grant's mode and the pre-write
    /// sample. A blocked or priority-rejected lane has no physical effect.
    pub fn observed(
        self,
        port: Port,
        req: &CycleReq,
        old: u16,
    ) -> (WordView, [Option<WordLane>; 2]) {
        let Ok((offset, dot)) = self.mapping(port, req.addr) else {
            return (WordView::Linear, [None; 2]);
        };
        let view = if dot {
            WordView::Dot
        } else if !self.split {
            WordView::Linear
        } else if port == Port::Main && req.addr & 0x20000 != 0 {
            WordView::Cell
        } else {
            WordView::Packed
        };
        let write = req.kind.is_write();
        let data = if write { merge(old, req) } else { old }.to_be_bytes();
        let (packed, accepted) = if dot && write {
            self.dot_result(old, data)
        } else {
            (data[0] << 4 | data[1], [true; 2])
        };
        let lane = |i: usize| {
            accepted[i].then(|| WordLane {
                offset: u32::try_from(if dot { offset } else { offset + i }).expect("256 KiB"),
                mask: if dot { 0xf0 >> (4 * i) } else { 0xff },
                packed: if dot { packed } else { data[i] },
            })
        };
        let lanes = match req.strobes() {
            (true, true) => [lane(0), lane(1)],
            (true, false) => [lane(0), None],
            (false, true) => [lane(1), None],
            (false, false) => [None; 2],
        };
        (view, lanes)
    }

    /// The physical bytes actually written, even when the new value equals the old byte.
    pub fn written_bytes(self, port: Port, req: &CycleReq, old: u16) -> [Option<(usize, u8)>; 2] {
        let (view, lanes) = self.observed(port, req, old);
        let mut bytes = [None; 2];
        for lane in lanes.into_iter().flatten() {
            let offset = lane.offset as usize;
            let index = if view == WordView::Dot { 0 } else { offset & 1 };
            bytes[index] = Some((offset, lane.packed));
        }
        bytes
    }

    fn dot_result(self, old: u16, data: [u8; 2]) -> (u8, [bool; 2]) {
        let before = old.to_be_bytes();
        let pixels = data.map(|byte| byte & 15);
        let accepted = core::array::from_fn(|i| match self.priority {
            0 => true,
            1 => before[i] == 0,
            2 => pixels[i] != 0,
            _ => false,
        });
        let result = |i: usize| if accepted[i] { pixels[i] } else { before[i] };
        (result(0) << 4 | result(1), accepted)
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
            let (value, _) = self.dot_result(old, merge(old, req).to_be_bytes());
            assert!(ram.set(physical, value));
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
    pub fn valid(self) -> bool {
        matches!(self.arbiter_period, 1 | 2 | 4)
            && self.refresh_period > self.refresh_busy
            && self.refresh_period % u16::from(self.arbiter_period) == 0
            && self.refresh_busy % u16::from(self.arbiter_period) == 0
    }
    pub fn select(self, edge: u64) -> u64 {
        let period = u64::from(self.arbiter_period);
        let arb = edge.saturating_add(edge.wrapping_neg() & (period - 1));
        arb.saturating_add(
            u64::from(self.refresh_busy).saturating_sub(arb % u64::from(self.refresh_period)),
        )
    }
    pub fn bytes(self) -> [u8; 7] {
        let mut bytes = [0; 7];
        bytes[0] = self.arbiter_period;
        bytes[1..3].copy_from_slice(&self.refresh_period.to_be_bytes());
        bytes[3..5].copy_from_slice(&self.refresh_busy.to_be_bytes());
        bytes[5..7].copy_from_slice(&self.dma_power_word.to_be_bytes());
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, Port, interleave};
    use top_state::{MemBlock, MemClass, MemId};

    #[test]
    fn reserved_dot_priority_accepts_neither_pixel() {
        let mut mode = Mode::POWER;
        mode.command(Port::Sub, 0x1c);
        assert_eq!(mode.dot_result(0x0a0b, [1, 2]), (0xab, [false; 2]));
    }

    #[test]
    fn peek_main_window_handles_2m_ownership_and_1m_bank_switches() {
        let mut ram = MemBlock::new(
            MemId {
                path: *b"WDT ",
                key: 1,
            },
            MemClass::Volatile,
            0x4_0000,
        );
        // Seed distinct bytes in 2M order across both banks and the 128 KiB boundary.
        assert!(ram.set(0, 0x11));
        assert!(ram.set(1, 0x22));
        assert!(ram.set(2, 0x33));
        assert!(ram.set(3, 0x44));
        assert!(ram.set(0x1_fffe, 0x55));
        assert!(ram.set(0x1_ffff, 0x66));
        assert!(ram.set(interleave(0, 0x1_fffe), 0x77));
        assert!(ram.set(interleave(0, 0x1_fffe) + 1, 0x88));
        assert!(ram.set(interleave(1, 0x1_fffe), 0x99));
        assert!(ram.set(interleave(1, 0x1_fffe) + 1, 0xaa));

        // 2M mode, Main owns Word RAM.
        let mut mode = Mode::POWER;
        assert_eq!(mode.peek_main_window(0, &ram), Some(0x11));
        assert_eq!(mode.peek_main_window(1, &ram), Some(0x22));
        assert_eq!(mode.peek_main_window(0x1_ffff, &ram), Some(0x66));
        assert_eq!(mode.peek_main_window(0x2_0000, &ram), None);

        // 2M mode, Sub owns Word RAM: still reads physical lower 128 KiB per RA contract.
        mode.command(Port::Main, 0x02);
        assert_eq!(mode.peek(Port::Main, 0x20_0000, &ram), None);
        assert_eq!(mode.peek_main_window(0, &ram), Some(0x11));
        assert_eq!(mode.peek_main_window(1, &ram), Some(0x22));
        assert_eq!(mode.peek_main_window(0x1_fffe, &ram), Some(0x55));
        assert_eq!(mode.peek_main_window(0x1_ffff, &ram), Some(0x66));

        // 1M mode, Bank 0 assigned to Main (RET = 0).
        mode.command(Port::Sub, 0x04);
        assert_eq!(mode.peek_main_window(0, &ram), Some(0x11));
        assert_eq!(mode.peek_main_window(1, &ram), Some(0x22));
        assert_eq!(mode.peek_main_window(0x1_fffe, &ram), Some(0x77));
        assert_eq!(mode.peek_main_window(0x1_ffff, &ram), Some(0x88));

        // 1M mode, Bank 1 assigned to Main (RET = 1).
        mode.command(Port::Sub, 0x05);
        assert_eq!(mode.peek_main_window(0, &ram), Some(0x33));
        assert_eq!(mode.peek_main_window(1, &ram), Some(0x44));
        assert_eq!(mode.peek_main_window(0x1_fffe, &ram), Some(0x99));
        assert_eq!(mode.peek_main_window(0x1_ffff, &ram), Some(0xaa));
        assert_eq!(mode.peek_main_window(0x2_0000, &ram), None);
    }
}
