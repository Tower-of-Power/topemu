// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance four-channel DMA controller (AGB `SoC`).
//!
//! **Used in** AGB-001, AGS-001/101 and OXY-001 GBA mode.
//!
//! **Overview.** Four bus masters move halfwords or words at the 16,777,216 Hz
//! board clock. Each unit reads before it writes. The peripheral clocks
//! continue while DMA owns the bus. The board charges each endpoint its own
//! width and wait-state costs (see `board.rs`).
//!
//! ## Register map
//!
//! Addresses below are offsets from `04000000`. Reset clears programmed
//! registers, transfer latches and requests. Masks are hexadecimal. SAD/DAD
//! read open bus. `CNT_L` reads zero at both byte lanes despite being write-only.
//! Unused bits in readable control registers read zero and ignore writes.
//!
//! ```text
//! ch   SAD  DAD  CNT_L CNT_H   SAD W     DAD W     CNT_L W  CNT_H R/W
//! 0    0B0  0B4  0B8   0BA    07FFFFFF  07FFFFFF  3FFF     F7E0
//! 1    0BC  0C0  0C4   0C6    0FFFFFFF  07FFFFFF  3FFF     F7E0
//! 2    0C8  0CC  0D0   0D2    0FFFFFFF  07FFFFFF  3FFF     F7E0
//! 3    0D4  0D8  0DC   0DE    0FFFFFFF  0FFFFFFF  FFFF     FFE0
//! ```
//!
//! SAD/DAD are 32-bit. `CNT_L` and `CNT_H` are 16-bit. `CNT_H` bits 5–6
//! select destination step (0 increment, 1 decrement, 2 fixed, 3 increment
//! and reload on repeat). Bits 7–8 select source step (same first three, code
//! 3 reserved and fixed in the baseline). The step magnitude is the unit
//! width. Bit 9 repeats, bit 10 selects word (clear for halfword), bit 11 is
//! DMA3 Game Pak DRQ, bits 12–13 select immediate/VBlank/HBlank/special,
//! bit 14 requests completion IRQ and bit 15 enables. \[1\]\[2\]
//!
//! ## Behaviour and quirks
//!
//! 1. **Latch and arm (consensus).** On enable 0→1 capture SAD, DAD and count,
//!    and round both addresses down to the effective width. Zero count means
//!    16,384 units on DMA0–2 or 65,536 on DMA3. A 32-bit CNT write applies the
//!    low half before the enable in the high half. Writing SAD/DAD/count
//!    afterward leaves the current latched transfer alone. A control rewrite
//!    with enable still set changes the controls without reloading the three
//!    latches and changes which event can request the channel. The reference
//!    masks programmed addresses on write and increments full working
//!    addresses. \[1\]\[2\]
//! 2. **Requests and arbitration (single-source, NanoBoyAdvance).** Immediate
//!    DMA requests at the enable write. VBlank requests on entry to line 160,
//!    HBlank at the visible-line HBlank edge (lines 0–159, including in forced
//!    blank). Two clocks after the request the channel becomes runnable. The
//!    first bus beat follows one startup internal cycle after arbitration.
//!    Lowest channel number wins. A higher-priority arrival waits until the
//!    current read/write unit ends, then preempts. A suspended channel resumes
//!    at its next unit, preserving address/count. Charge one entry and one
//!    exit cycle per contiguous DMA drain, including multiple pending channels;
//!    no second entry/exit pair per preemption. CPU bus requests wait, except
//!    a locked CPU transaction completes before DMA takes the bus. CPU
//!    internal cycles can overlap DMA ownership. This is the GBA board's
//!    arbitration policy under ADR-0032. \[2\]\[3\]\[4\]
//! 3. **Endpoint timing (single-source, NanoBoyAdvance).** Each channel run
//!    segment starts with a fresh cartridge burst. The first Game Pak beat
//!    of either endpoint is N (source before destination); subsequent beats
//!    are S. The cartridge counts forward on its own, whatever the address
//!    control: a source read is N again when the previous unit's source was
//!    the last unit of a 128 KiB ROM block, so a decrementing run pays for
//!    leaving the end of a block and not for entering its start. A write
//!    followed by a read shares one burst, and the read continues after the
//!    written halfword. This follows the hardware expectations of the
//!    `128kb-boundary` and `burst-into-tears` tests, which NanoBoyAdvance
//!    fails; the address captured by an N in a decrementing or fixed burst is
//!    open (U-2617). \[6\]\[7\] Destination writes keep the board's rule. Internal
//!    source/destination accesses have identical N/S costs. A word on ROM costs
//!    N+S or S+S, low half first, and EWRAM and video 16-bit ports use two
//!    halfword beats as specified by the board. Cartridge access evicts code
//!    prefetch under the same rules as CPU cartridge data. GBATEK describes
//!    the first source and destination as independently N and gives four
//!    overhead clocks when both are external. The baseline uses the shared
//!    burst and two overhead clocks above. \[1\]\[2\]\[3\]
//! 4. **Completion and repeat (consensus for normal transfers).** After the
//!    last write, request one IRQ for the channel when enabled. Non-repeating
//!    transfers and immediate transfers clear enable. Other repeating modes
//!    wait for another request with the current source, refreshed count from
//!    `CNT_L` and current destination, except destination mode 3 reloads the
//!    current programmed DAD aligned to width. FIFO always reloads count 4
//!    and keeps its fixed working destination. Disable clears pending/runnable
//!    work in the baseline, including a request in the two-cycle startup
//!    window. A running unit already in flight can finish (U-2619). \[1\]\[2\]
//! 5. **Special requests (single-source, NanoBoyAdvance).** DMA0 special
//!    has no trigger. DMA1 follows FIFO A requests and DMA2 FIFO B regardless
//!    of programmed DAD. At enable in special mode their effective width and
//!    control readback become word, the count is forced to four, destination
//!    is fixed, and the source follows its word step. Audio requests refill
//!    on the selected timer overflow when at most three words are queued,
//!    excluding the current playback word and before dequeuing a new word.
//!    GBATEK describes the refill point as 16 bytes.
//!    DMA3 special captures one programmed burst per line on lines 2–161.
//!    Arming is sampled as line 162 ends in the preceding frame. Each eligible
//!    line requests at line start +3, then follows the ordinary two-clock
//!    activation. Entry to line 162 disables a running capture. Repeat is
//!    required to keep subsequent bursts armed. DRQ is stored/read in DMA3
//!    only. The baseline has no external DRQ trigger, so use ordinary
//!    start timing even when bit 11 is set (U-2620). \[1\]\[2\]\[4\]\[5\]
//! 6. **Sources and residue (single-source, NanoBoyAdvance).** A source below
//!    `02000000` consumes one read clock and supplies the channel's retained
//!    data. It cannot read BIOS, even if the CPU is executing there. For a
//!    halfword write select the high half when DAD bit 1 is set, otherwise the
//!    low half. A read at or above `02000000` samples the normal board bus
//!    and updates both the channel latch and the shared DMA open-bus word.
//!    Duplicate a successful halfword read into both halves. A failed
//!    below-range read leaves both latches unchanged. The shared word is used
//!    by open-bus reads when the preceding bus transaction was DMA (including
//!    an unmapped read by the next DMA). Internal idle cycles do not consume
//!    that residue. Zero is the deterministic initial shared word (U-2618).
//!    DMA0 masks away Game Pak addressing on both ends; DMA1/2 can source ROM;
//!    only DMA3 can target it. The baseline routes DMA3 backup accesses through
//!    the ordinary 8-bit board port, despite GBATEK excluding SRAM DMA. EEPROM
//!    uses the cartridge's 16-bit serial aperture. \[1\]\[2\]\[3\]
//!
//! ## Independent test vectors
//!
//! Each row starts from reset unless it explicitly sets up earlier traffic.
//! Request time is the control-write completion or external trigger edge.
//!
//! 1. DMA3 control `FFFF` readback → `FFE0`; same DMA0 → `F7E0`, with
//!    special DMA0 inert. Reading `CNT_L` after writing any value → zero. \[2\]
//! 2. DMA3 immediate, two words IWRAM→EWRAM at t=0, no contention → runnable
//!    at t=2, first read completes at t=4, writes at t=10 and t=17,
//!    board released at t=18. Enable clears at t=17. \[2\]\[3\]
//! 3. DMA1 and DMA3 each request a single IWRAM halfword to the same
//!    IWRAM destination on one VBlank edge at t=0 → DMA1 writes at t=5,
//!    DMA3 writes at t=7, release at t=8. Final value is DMA3's. \[2\]\[3\]
//! 4. DMA3 immediate two words WS0→IWRAM with WAITCNT=0, prefetch off,
//!    source `0801FFFC` → read costs 8, 8 (second crosses 128 KiB),
//!    total from request to release 22 clocks. At `0801FFF8` → 8, 6 and
//!    20 clocks. \[2\]\[3\]
//! 5. DMA2 repeating HBlank, halfword count 1, destination reload. Set two
//!    source halfwords to `4567,89AB`. Two visible `HBlanks` → same destination
//!    receives `4567` then `89AB`; enable remains set. \[1\]\[2\]
//! 6. DMA1 special, halfword control/count 1, word-aligned IWRAM source,
//!    FIFO A destination, repeat. FIFO A requests at t=0 → four word writes
//!    to the same port at t=5,7,9,11; DMA1 control reads word mode. \[2\]\[3\]
//! 7. DMA0 word from IWRAM `89ABCDEF`, then two DMA0 halfword units sourced
//!    below `02000000` to a word-aligned destination → `CDEF,89AB`. A CPU
//!    open-bus word read immediately after DMA returns `89ABCDEF`. \[2\]\[3\]
//!
//! ## Known unknowns
//!
//! - U-2618 — initial shared DMA residue and lifetime on unusual handoffs.
//! - U-2619 — DMA control byte mirroring, cancellation and self-modification.
//! - U-2620 — DMA3 capture arming details and external Game Pak DRQ.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK, GBA DMA Transfers](https://problemkaputt.de/gbatek.htm#gbadmatransfers),
//!    local snapshot `gbatek.htm:2267–2416`.
//! 2. NanoBoyAdvance \[NBA\], `src/nba/src/hw/dma/dma.cc:11–53,75–263,265–451`,
//!    `src/nba/src/hw/dma/dma.hh:30–36,80–86,128–134`.
//! 3. \[NBA\], `src/nba/src/bus/bus.cc:81–176,184–280,298–307`,
//!    `src/nba/src/bus/timing.cc:9–36,134–171` and
//!    `src/nba/src/bus/io.cc:44–59,645–671`.
//! 4. \[NBA\], `src/nba/src/hw/ppu/ppu.cc:103–205,236–247`.
//! 5. \[NBA\], `src/nba/src/hw/apu/apu.cc:49–95`.
//! 6. [hw-test](https://github.com/nba-emu/hw-test)
//!    `40355cb46285d623be12f961d8d3ce8d6becbe24`,
//!    `bus/128kb-boundary/source/main.c:18–56,61–101`,
//!    `dma/burst-into-tears/source/main.c:9–41`.
//! 7. [Mesen2](https://github.com/SourMesen/Mesen2)
//!    `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!    `Core/GBA/GbaDmaController.cpp:174–201,221–251`,
//!    `Core/GBA/GbaWaitStates.h:65–72`.
//!
//! \[NBA\] [NanoBoyAdvance](https://github.com/nba-emu/NanoBoyAdvance)
//! revision `55b5cf0ae3d929582ac5bfd486558173502b8354`.

use top_agb_ppu::ports::CaptureControl;
use top_bus::Size;
use top_state::Pod;
use top_time::gba::MasterCycle;

use crate::bus::{Region, merge_bytes};
use crate::ports::{DmaFraming, DmaRequest};

#[derive(Clone, Copy, Pod)]
pub struct Channel {
    #[id(1)]
    pub sad: u32,
    #[id(2)]
    pub dad: u32,
    #[id(3)]
    pub count: u16,
    #[id(4)]
    pub control: u16,
    #[id(5)]
    pub source: u32,
    #[id(6)]
    pub dest: u32,
    #[id(7)]
    pub remaining: u32,
    #[id(8)]
    total: u32,
    #[id(9)]
    pub data: u32,
    #[id(10)]
    pub ready: Option<u64>,
    #[id(11)]
    pub runnable: bool,
}

impl Channel {
    /// Channel at power-on and after a console reset.
    const COLD: Self = Self {
        // Reset clears the programmed registers (register map).
        sad: 0,
        dad: 0,
        count: 0,
        control: 0,
        // Reset clears the working latches. The enable edge captures them
        // from the registers before the first unit (note 1).
        source: 0,
        dest: 0,
        remaining: 0,
        total: 0,
        // The deterministic initial residue of an invalid source (U-2618).
        data: 0,
        // Reset clears transfer requests.
        ready: None,
        runnable: false,
    };

    fn enabled(self) -> bool {
        self.control & 0x8000 != 0
    }

    fn mode(self) -> u16 {
        (self.control >> 12) & 3
    }

    fn fifo(self, index: usize) -> bool {
        self.mode() == 3 && matches!(index, 1 | 2)
    }

    fn reload_count(&mut self, index: usize) {
        self.total = if self.fifo(index) {
            4
        } else if self.count != 0 {
            u32::from(self.count)
        } else if index == 3 {
            65_536
        } else {
            16_384
        };
        self.remaining = self.total;
    }

    pub const fn size(self) -> Size {
        if self.control & 0x0400 != 0 {
            Size::Long
        } else {
            Size::Word
        }
    }

    /// The unit before this one read the last Game Pak unit of a 128 KiB
    /// block, so this source read is N.
    pub fn follows_block_end(self, wram: u32) -> bool {
        let size = self.size() as u32;
        let previous = match self.control >> 7 & 3 {
            1 => self.source.wrapping_add(size),
            2 => self.source,
            _ => self.source.wrapping_sub(size),
        };
        previous & 0x1_ffff & !(size - 1) == 0x2_0000 - size
            && matches!(Region::at(previous, wram), Region::Rom(_))
    }

    pub const fn framing(self) -> DmaFraming {
        DmaFraming {
            burst_count: self.total,
            first_unit: self.remaining == self.total,
            last_unit: self.remaining == 1,
        }
    }

    fn post(&mut self, at: u64) {
        if self.ready.is_none() && !self.runnable {
            self.ready = Some(at + 2);
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Dma {
    #[id(1)]
    pub channels: [Channel; 4],
    #[id(2)]
    capture_armed: bool,
    #[id(3)]
    pub unit: Option<u8>,
    #[id(4)]
    pub segment: Option<u8>,
    #[id(5)]
    pub pak_sequential: bool,
    #[id(6)]
    pub startup: Option<u64>,
    #[id(7)]
    pub drain: Option<u64>,
    #[id(8)]
    pub seq: u32,
}

impl Dma {
    /// Controller at power-on and after a console reset.
    pub const COLD: Self = Self {
        channels: [Channel::COLD; 4],
        // Video capture arms only as line 162 ends (note 5).
        capture_armed: false,
        // No channel owns the bus, so no transfer is in progress.
        unit: None,
        segment: None,
        pak_sequential: false,
        startup: None,
        drain: None,
        // The transaction count starts at zero.
        seq: 0,
    };

    /// Accept a peripheral request using the controls at this edge.
    pub fn request(&mut self, at: MasterCycle, line: DmaRequest) {
        for (index, ch) in self.channels.iter_mut().enumerate() {
            let accepts = match line {
                DmaRequest::VBlank => ch.mode() == 1,
                DmaRequest::HBlank => ch.mode() == 2,
                DmaRequest::FifoA => index == 1 && ch.mode() == 3,
                DmaRequest::FifoB => index == 2 && ch.mode() == 3,
                DmaRequest::CaptureLine => index == 3 && ch.mode() == 3 && self.capture_armed,
            };
            if accepts && ch.enabled() {
                ch.post(at.0);
            }
        }
    }

    /// Apply capture control before bus effects and return the new arm latch.
    pub fn capture_control(&mut self, _at: MasterCycle, cmd: CaptureControl) -> bool {
        let ch = &mut self.channels[3];
        match cmd {
            CaptureControl::SampleArm => self.capture_armed = ch.enabled() && ch.mode() == 3,
            CaptureControl::EndField => {
                if self.capture_armed && ch.enabled() {
                    ch.control &= !0x8000;
                    ch.ready = None;
                    ch.runnable = false;
                }
                self.capture_armed = false;
            }
        }
        self.capture_armed
    }

    pub const fn capture_armed(&self) -> bool {
        self.capture_armed
    }

    #[must_use]
    pub fn next_deadline(&self) -> Option<MasterCycle> {
        self.startup
            .into_iter()
            .chain(self.drain)
            .chain(self.channels.iter().filter_map(|ch| ch.ready))
            .min()
            .map(MasterCycle)
    }

    pub fn activate(&mut self, at: u64) {
        for channel in &mut self.channels {
            if channel.ready.is_some_and(|due| due <= at) {
                channel.ready = None;
                channel.runnable = true;
            }
        }
    }

    pub fn ready(&self) -> Option<u8> {
        (0..4_u8).find(|&index| self.channels[usize::from(index)].runnable)
    }

    pub fn read(&self, offset: u16) -> Option<u8> {
        let reg = offset - 0xb0;
        let ch = self.channels[usize::from(reg / 12)];
        match reg % 12 {
            8 | 9 => Some(0),
            10 => Some(ch.control.to_le_bytes()[0]),
            11 => Some(ch.control.to_le_bytes()[1]),
            _ => None,
        }
    }

    pub fn write(&mut self, at: u64, offset: u16, size: Size, value: u32) {
        let reg = offset - 0xb0;
        let index = usize::from(reg / 12);
        let ch = &mut self.channels[index];
        match reg % 12 {
            lane @ 0..=3 => {
                let mask = if index == 0 { 0x07ff_ffff } else { 0x0fff_ffff };
                ch.sad = merge_bytes(ch.sad, lane, size, value) & mask;
            }
            lane @ 4..=7 => {
                let mask = if index == 3 { 0x0fff_ffff } else { 0x07ff_ffff };
                ch.dad = merge_bytes(ch.dad, lane - 4, size, value) & mask;
            }
            lane => {
                let old = u32::from(ch.count) | (u32::from(ch.control) << 16);
                let next = merge_bytes(old, lane - 8, size, value);
                ch.count =
                    crate::bus::low_halfword(next) & if index == 3 { 0xffff } else { 0x3fff };
                if lane + size as u16 > 10 {
                    let enabled = ch.enabled();
                    ch.control = (next >> 16) as u16 & if index == 3 { 0xffe0 } else { 0xf7e0 };
                    if ch.enabled() && ch.fifo(index) {
                        ch.control |= 0x0400;
                    }
                    if !ch.enabled() {
                        ch.ready = None;
                        ch.runnable = false;
                    } else if !enabled {
                        let mask = !(ch.size() as u32 - 1);
                        ch.source = ch.sad & mask;
                        ch.dest = ch.dad & mask;
                        ch.reload_count(index);
                        if ch.mode() == 0 {
                            ch.post(at);
                        }
                    }
                }
            }
        }
    }

    pub fn complete_unit(&mut self, index: u8, size: Size) -> u16 {
        let ch = &mut self.channels[usize::from(index)];
        let width = size as u32;
        let dest_step = (ch.control >> 5) & 3;
        let source_step = (ch.control >> 7) & 3;
        ch.source = match source_step {
            0 => ch.source.wrapping_add(width),
            1 => ch.source.wrapping_sub(width),
            _ => ch.source,
        };
        if !ch.fifo(usize::from(index)) {
            ch.dest = match dest_step {
                0 | 3 => ch.dest.wrapping_add(width),
                1 => ch.dest.wrapping_sub(width),
                _ => ch.dest,
            };
        }
        ch.remaining = ch.remaining.saturating_sub(1);
        self.unit = None;
        if ch.remaining != 0 && ch.enabled() {
            return 0;
        }
        ch.ready = None;
        ch.runnable = false;
        if !ch.enabled() {
            return 0;
        }
        let irq = if ch.control & 0x4000 != 0 {
            1 << (8 + index)
        } else {
            0
        };
        if ch.control & 0x0200 == 0 || ch.mode() == 0 {
            ch.control &= !0x8000;
        } else {
            ch.reload_count(usize::from(index));
            if dest_step == 3 && !ch.fifo(usize::from(index)) {
                ch.dest = ch.dad & !(width - 1);
            }
        }
        irq
    }

    pub fn valid(&self, next: u64) -> bool {
        self.unit.is_none_or(|ch| ch < 4)
            && self.segment.is_none_or(|ch| ch < 4)
            && self
                .startup
                .is_none_or(|due| due == next && self.segment.is_none())
            && self.drain.is_none_or(|due| {
                due == next
                    && self.unit.is_none()
                    && self.segment.is_none()
                    && self.startup.is_none()
            })
            && self
                .unit
                .is_none_or(|channel| self.segment == Some(channel))
            && self.channels.iter().all(|ch| {
                ch.total <= 65_536
                    && ch.remaining <= ch.total
                    && ch.ready.is_none_or(|due| (next..=next + 1).contains(&due))
                    && !(ch.ready.is_some() && ch.runnable)
                    && (ch.ready.is_none() && !ch.runnable || ch.enabled() && ch.remaining > 0)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::Channel;

    /// Clocks of the four word reads in the `DMA DEC` rows of hw-test's
    /// `128kb-boundary`: 8 N, 6 S on the Game Pak and 1 on OAM.
    #[test]
    fn a_decrementing_source_is_n_after_the_last_word_of_a_block() {
        for (first, clocks) in [
            (0x0800_0008, 21),
            (0x0800_0408, 26),
            (0x0802_0000, 28),
            (0x0802_0008, 26),
            (0x0804_0000, 28),
            (0x0804_0008, 26),
        ] {
            let mut channel = Channel {
                control: 0x8480,
                source: first,
                ..Channel::COLD
            };
            let mut sum = 0;
            for unit in 0..4 {
                let n = unit == 0 || channel.follows_block_end(0x0d00_0020);
                sum += match channel.source >> 24 {
                    7 => 1,
                    _ if n => 8,
                    _ => 6,
                };
                channel.source -= 4;
            }
            assert_eq!(sum, clocks, "{first:08x}");
        }
    }

    /// The same rule for a fixed source, which no test ROM measures (U-2617).
    #[test]
    fn a_fixed_source_on_the_last_word_of_a_block_is_always_n() {
        for (source, n) in [(0x0801_fffc, true), (0x0802_0000, false)] {
            let channel = Channel {
                control: 0x8500,
                source,
                ..Channel::COLD
            };
            assert_eq!(channel.follows_block_end(0x0d00_0020), n, "{source:08x}");
        }
    }
}
