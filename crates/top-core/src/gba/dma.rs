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
//!    are S except that the board forces N at a 128 KiB ROM boundary. Internal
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
//!
//! \[NBA\] [NanoBoyAdvance](https://github.com/nba-emu/NanoBoyAdvance)
//! revision `55b5cf0ae3d929582ac5bfd486558173502b8354`.
