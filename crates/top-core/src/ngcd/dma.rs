// SPDX-License-Identifier: MPL-2.0
//! LC8953 / LC98000 DMA controller on Neo Geo CD — programmable one-channel DMA engine used by the CD firmware.
//!
//! # Used in
//!
//! Neo Geo CD front loader and early top loader (LC8953), late top loader
//! (LC98000 family) and CDZ (LC8953-compatible programming). The upload
//! aperture it writes through is in `crates/top-core/src/ngcd/board.rs`.
//!
//! # Overview
//!
//! The LC8953 includes a programmable interrupt handler, 68000 bus-master
//! signals, high/low data strobes, and a one-channel DMA engine with a
//! 16-instruction microprogram, comparison and conditional jumps. The LC98000
//! is reported as the later compatible part. Only the observable transfers
//! covered by the references are documented here.
//!
//! # Register / port map
//!
//! ### 5.2 Programming and operations
//!
//! All offsets here are in $FF0000. A1 and A2 name DMA address **registers**,
//! independent of their use as source or destination. Their high and low halves
//! are written independently. The normal BIOS transaction clears the
//! controller, loads the program words and operands, and writes $40 to start.
//! \[1], \[2], \[3], \[4], \[5] (consensus for register locations and the
//! firmware-facing sequence).
//!
//! ```text
//! Offset           Access  Fields and side effects
//! $061             B R/W   A write of $00 clears control and operands. $40 starts. Others ignored in Geolith. Read $40 while active, else $00. MAME starts on any low-lane value with bit 6 set.
//! $064 / $066      W W     A1 high / low.
//! $068 / $06A      W W     A2 high / low.
//! $06C / $06E      W W     Fill operands. Geolith takes $06C and ignores $06E. MAME and FBNeo also latch $06E but their known fills use $06C.
//! $070 / $072      W W     32-bit iteration count, high / low. Units depend on the operation.
//! $07E, $080–$08E  9 W W   144-bit packed program (16 × 9-bit instructions). Geolith dispatches on the first word and ignores the remaining eight. They may be retained for diagnostics, with zero readback as in Geolith.
//! ```
//!
//! The table describes one iteration. Subsequent iterations use the updated
//! internal addresses. Unless stated otherwise, each word store advances its
//! CPU-space destination by two. An 8-bit destination accepts the low byte of
//! each word. \[6], \[7], \[8], \[9], \[2].
//!
//! ```text
//! Program first word  Operation                                                                                                                                                                                                                                                   A1 / A2               Evidence
//! $FFC5, $FF89        One big-endian decoder-buffer word to destination. Advance buffer address by two.                                                                                                                                                                           Destination / unused  [6], [7] (consensus for copy result on program RAM for ordinary armed transfers, $FF89 reported on front loader). MAME/FBNeo use individual byte stores for $FFC5, diverging on narrow destinations.
//! $FC2D               One decoder word `$HHLL` becomes word stores `$00HH`, `$HHLL` at D and D+2. Advances decoder address by two, D by four. Narrow destinations retain H then L.                                                                                                Destination / unused  [6], [7], [8], [9] (single-source (Geolith) for the full-width result against MAME/FBNeo's two byte writes at D and D+2)
//! $FE3D, $FE6D        One 16-bit word copied forward, source and destination both +2. Use underlying program RAM, including under the vector overlay, and permit explicit writes of zero vectors as part of the unpatched baseline.                                               Source / destination  [6], [7], [8], [9], [2] (consensus for transfer direction and ordinary RAM data, CDZ and CDM4 program distinction in the wiki)
//! $E2DD, $F2DD        One source word `$HHLL` becomes `$LLHH` at D and `$HHLL` at D+2. Source +2, destination +4. Narrow destinations retain H then L.                                                                                                                            Source / destination  [6], [7], [8], [9], [2] (single-source (Geolith) for full-width result where others zero-extend each byte)
//! $FFCD, $FFDD        One word of the fill operand at $FF006C.                                                                                                                                                                                                                    Destination / unused  [6], [7], [8], [9], [2] (consensus)
//! $FEF5               Two words containing the current destination's 32-bit address, high word then low word. Destination +4.                                                                                                                                                     Destination / unused  [6], [7], [8], [9] (consensus)
//! $CFFD               Four word stores from the current 32-bit destination address. The stored words take the low 16 bits after shifting the address right by 24, 16, 8 and 0, respectively. Their low bytes spell the address high byte first on 8-bit targets. Destination +8.  Destination / unused  [6], [8], [9] (consensus for the four stores)
//! ```
//!
//! Geolith resolves destination geometry from the first address (program DRAM,
//! palette, or the selected upload area) and keeps that target for the
//! operation. Index wrap is within the selected array/bank, including at a
//! window boundary. For memory-to-memory modes it first requires A1 to resolve
//! to one of these regions, then resolves A2 independently and reads from
//! program DRAM indexed by the low 21 bits of A1. Source words read forward
//! from RAM as it exists at that iteration, including prior writes by an
//! overlapping copy. `NeoCD` and MAME route reads through more of the ordinary
//! memory map. Successful Geolith transfers leave the programmed A1, A2 and
//! count intact. \[6], \[7], \[8], [U-0708] (single-source (Geolith) for region
//! restrictions and operand writeback).
//! ### 5.3 Completion, IRQ and unsupported programs
//!
//! 1. A start with nonzero count runs synchronously inside the triggering 68000
//!    strobe in Geolith. The 68000 does not issue intervening cycles and cannot
//!    observe partial writes from another instruction. The public reference
//!    supplies no separate cycle charge. MAME has per-mode idle placeholders
//!    whose helper only returns its argument. Sanyo documents bus grant pins
//!    and I/O strobes, so this atomic behavior is the current emulation
//!    baseline, with the physical ownership selected by the DMA sequencer and
//!    measured latency unresolved. Because a transfer is atomic, no snapshot
//!    can land inside one; the state that persists across save/restore is the
//!    programmed registers, the board busy flag, any armed decoder transfer and
//!    a pending completion IRQ, and DMA1 tests restore at those boundaries
//!    (before the start strobe, after completion with the IRQ still pending).
//!    \[6], \[3], \[8], \[10] pp. 5–6, [U-0709] (single-source (Geolith) for
//!    visibility and timing, official for pins).
//!
//! 2. Decoder-sourced modes require a decoder transfer already armed. With the
//!    decoder reporting idle, clear board busy without copying or completing a
//!    decoder transfer. Otherwise copy the programmed count capped to
//!    `floor((decoder byte-count + 1) / 2)` when that limit is nonzero. Source
//!    addressing wraps across the 64 KiB decoder buffer. If the limit computes
//!    zero, Geolith uses the programmed count. The optional $400-word limit and
//!    BIOS length rewrite are excluded. `NeoCD` and `FBNeo` have their own length
//!    workarounds. The MAME CD device rejects an unarmed transfer, a disabled
//!    output, or a request whose source plus length exceeds its decoder buffer.
//!    \[6], \[11], \[7], \[9], \[12], [U-0710] (single-source (Geolith)).
//!
//! 3. Publish all stores first, then signal decoder end-of-transfer for those
//!    two decoder-sourced operations. Geolith observes decoder idle, advances
//!    the decoder address by its pre-clear byte-count plus one, clears that
//!    count and sets the decoder transfer-end flag. Clear board busy last. This
//!    callback sets a decoder flag without asserting a new level-2 interrupt.
//!    Decoder sector-ready and drive communication IRQs remain separate.
//!    `NeoCD`'s end handler lacks the transfer-end flag and MAME sets its modeled
//!    transfer status while suppressing a separate completion IRQ. \[6], \[13],
//!    \[14], \[15], \[12], [U-0704], [U-0709] (single-source (Geolith) for
//!    completion flag/IRQ ordering).
//!
//! 4. With a nonzero count and an unsupported first word or target, diagnose
//!    and finish with busy clear, without a write, decoder completion or
//!    interrupt. The first-word dispatch recognizes that word even with
//!    different extension words. Count zero is a Geolith special case that
//!    makes no writes and leaves board busy set. A clear, reset or subsequent
//!    completed start releases that state. Record the raw arguments for
//!    diagnostics and preserve them in a state snapshot if they can affect
//!    subsequent reads or writes. \[3], \[6], \[7], \[8], [U-0708]
//!    (single-source (Geolith) for status after completion and zero count).
//!
//! The owner's FMV source programs a 1,024-word $FFC5 transfer to program DRAM
//! for each data sector, with separate CPU uploads to sprite and PCM and
//! explicit bank selection. Its published benchmark tested a CDZ image in MAME
//! 0.285 through frame 1,800 and two PCM-bank transitions. This is
//! reference-software usage and emulator-run evidence for a sustained path. the
//! evidence index below, the evidence index below, the evidence index below
//! (single-source (owner's homebrew and MAME run)).
//!
//! # Behaviour and quirks
//!
//! # Known unknowns
//!
//! - [U-0708] — Neo Geo CD DMA program decoding and operands
//! - [U-0709] — Neo Geo CD DMA arbitration, cycle cost and completion edge
//! - [U-0710] — Neo Geo CD oversized decoder descriptors
//! - [U-0704] — Neo Geo CD IRQ masks, priority and extra vectors
//!
//! # References
//!
//! 1. Registers,
//!    [Registers](https://wiki.neogeodev.org/index.php/Memory_mapped_registers)
//!
//! 2. LC8953, [LC8953](https://wiki.neogeodev.org/index.php/LC8953)
//!
//! 3. G-reg,
//!    [G-reg](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L983-L1286)
//!    — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:983-1286`.
//!
//! 4. N-registers,
//!    [N-registers](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory_cdintf.cpp#L13-L22)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_cdintf.cpp:13-22`,
//!    `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory_cdintf.cpp:75-402`.
//!
//! 5. M-registers,
//!    [M-registers](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L179-L398)
//!    — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:179-398`,
//!    `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:483-523`.
//!
//! 6. G-DMA,
//!    [G-DMA](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L651-L980)
//!    — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:651-980`.
//!
//! 7. N-DMA,
//!    [N-DMA](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/memory.cpp#L255-L356)
//!    — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:255-356`,
//!    `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/memory.cpp:365-600`.
//!
//! 8. M-DMA,
//!    [M-DMA](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L527-L530)
//!    — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:527-530`,
//!    `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:580-836`.
//!
//! 9. F-DMA,
//!    [F-DMA](https://github.com/finalburnneo/FBNeo/blob/c6e0c6995e71524e90757740645c857257cefd44/src/burn/drv/neogeo/neo_run.cpp#L2662-L2701)
//!    — `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:2662-2701`,
//!    `ref:
//!    FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp:2949-3216`.
//!
//! 10. Sanyo,
//!     [Sanyo](https://manuals.plus/m/c5322c995be37ddadc75e13c9a77ad19dd309b20a266f3ba92178bd677830de1)
//!     — LC8953, ENN3411B, pp. 1, 5–6 and 8. Manufacturer datasheet, independent
//!     of Neo Geo CD board wiring.
//!
//! 11. G-sector,
//!     [G-sector](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_cd.c#L232-L237)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:232-237`,
//!     `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_cd.c:1759-1824`.
//!
//! 12. M-CD,
//!     [M-CD](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/shared/megacdcd.cpp#L1224-L1256)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1117-1141`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1160-1173`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/shared/megacdcd.cpp:1224-1256`.
//!
//! 13. G-DMA-end,
//!     [G-DMA-end](https://github.com/libretro/geolith-libretro/blob/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43/src/geo_lc8951.c#L236-L248)
//!     — `ref:
//!    Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_lc8951.c:236-248`.
//!
//! 14. N-DMA-end,
//!     [N-DMA-end](https://github.com/libretro/neocd_libretro/blob/b1e04c738cb48a1dae0574b8877f6a116d270ca1/src/lc8951.cpp#L376-L382)
//!     — `ref:
//!    neocd_libretro@b1e04c738cb48a1dae0574b8877f6a116d270ca1:src/lc8951.cpp:376-382`.
//!
//! 15. M-IRQ,
//!     [M-IRQ](https://github.com/mamedev/mame/blob/7713cf7196a5f412c206117ce2c0d01320e5379f/src/mame/snk/neogeocd.cpp#L862-L863)
//!     — `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:862-863`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:938-945`,
//!     `ref:
//!    MAME@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeocd.cpp:1006-1067`.
//!
//! [U-0708]: archived source
//! [U-0709]: archived source
//! [U-0710]: archived source
//! [U-0704]: archived source
use super::{
    Grid,
    board::{Controls, DECODER_RAM, DmaTarget, Memory, PROGRAM},
    later,
};
use alloc::{vec, vec::Vec};
use top_bus::{
    CycleReq, Event, HackId, NeoDmaMode, NeoDmaOutcome, NeoDmaSource, NeoDmaTarget, Size,
};
use top_state::{MemBlock, pod_struct};

mod evidence;

pub(super) const HYPOTHESIS: HackId = HackId::NgcdAtomicDma;
pub(super) const COST_REVISION: u8 = 1;
#[derive(Clone, Copy)]
pub(super) struct Dma {
    addresses: [u32; 2],
    fill: [u16; 2],
    count: u32,
    program: [u16; 9],
    busy: bool,
    pub(super) release: Option<u64>,
    pub(super) fired: bool,
    revision: u8,
}

pod_struct!(Dma {
    1 => addresses: [u32; 2], 2 => fill: [u16; 2], 3 => count: u32,
    4 => program: [u16; 9], 5 => busy: bool, 6 => release: Option<u64>,
    7 => fired: bool, 8 => revision: u8,
});

impl Dma {
    pub(super) const fn new() -> Self {
        Self {
            addresses: [0; 2],
            fill: [0; 2],
            count: 0,
            program: [0; 9],
            busy: false,
            release: None,
            fired: false,
            revision: COST_REVISION,
        }
    }

    pub(super) fn clear(&mut self) {
        // The clear strobe resets operands and busy. The loaded program,
        // decoder endpoint and hypothesis history are separate latches.
        self.addresses = [0; 2];
        self.fill = [0; 2];
        self.count = 0;
        self.busy = false;
    }

    pub(super) const fn mode_word(&self) -> u16 {
        self.program[0]
    }

    pub(super) const fn status(self) -> u16 {
        if self.busy { 0x40 } else { 0 }
    }

    pub(super) fn write_operand(&mut self, slot: usize, value: u16) {
        match slot {
            0x64..=0x6a => set_half(&mut self.addresses[(slot - 0x64) / 4], slot, value),
            0x6c | 0x6e => self.fill[(slot - 0x6c) / 2] = value,
            0x70 | 0x72 => set_half(&mut self.count, slot, value),
            0x7e..=0x8e => self.program[(slot - 0x7e) / 2] = value,
            _ => unreachable!("DMA operand slot"),
        }
    }

    pub(super) fn is_start(req: &CycleReq) -> bool {
        req.kind.is_write()
            && req.addr & 0xf0_0000 == 0xf0_0000
            && matches!(
                (req.size, req.addr & 0x1ff),
                (Size::Byte, 0x61) | (Size::Word, 0x60)
            )
            && req.data & 0xff == 0x40
    }

    pub(super) fn valid(self) -> bool {
        self.revision == COST_REVISION
            && self.release.is_none_or(|at| {
                self.fired
                    && !self.busy
                    && (at == u64::MAX || at % u64::from(Grid::M68000.get()) == 0)
            })
    }

    pub(super) fn prepare(c: &Controls, palette_bank: bool) -> Start {
        let dma = &c.dma;
        if dma.count == 0 {
            return Start::Zero;
        }
        let Some(mode) = Mode::decode(dma.program[0]) else {
            return Start::Unsupported;
        };
        let [a1, a2] = dma.addresses;
        let address = if mode.uses_memory_source() {
            if DmaTarget::resolve(c, palette_bank, a1).is_none() {
                return Start::Unsupported;
            }
            a2
        } else {
            a1
        };
        let Some(target) = DmaTarget::resolve(c, palette_bank, address) else {
            return Start::Unsupported;
        };
        let mut count = dma.count;
        if mode.uses_decoder() {
            if !c.decoder.transfer.armed {
                return Start::Unarmed;
            }
            let limit = u32::from(c.decoder.transfer.dbc).div_ceil(2);
            if limit != 0 {
                count = count.min(limit);
            }
        }
        Start::Transfer(Transfer {
            mode,
            target,
            address,
            count,
        })
    }

    pub(super) fn rejection(self, at: u64) -> Event {
        Event::NgcdDmaRejected {
            at,
            addresses: self.addresses,
            fill: self.fill,
            count: self.count,
            program: self.program,
        }
    }
}

fn set_half(register: &mut u32, slot: usize, value: u16) {
    let shift = if slot & 2 == 0 { 16 } else { 0 };
    *register = (*register & !(0xffff << shift)) | (u32::from(value) << shift);
}

#[derive(Clone, Copy)]
enum Mode {
    Fill,
    Copy,
    Expand,
    DecoderCopy,
    DecoderExpand,
    AddressWords,
    AddressBytes,
}

impl Mode {
    const fn decode(first: u16) -> Option<Self> {
        Some(match first {
            0xffcd | 0xffdd => Self::Fill,
            0xfe3d | 0xfe6d => Self::Copy,
            0xe2dd | 0xf2dd => Self::Expand,
            0xffc5 | 0xff89 => Self::DecoderCopy,
            0xfc2d => Self::DecoderExpand,
            0xfef5 => Self::AddressWords,
            0xcffd => Self::AddressBytes,
            _ => return None,
        })
    }

    const fn uses_memory_source(self) -> bool {
        matches!(self, Self::Copy | Self::Expand)
    }

    const fn uses_decoder(self) -> bool {
        matches!(self, Self::DecoderCopy | Self::DecoderExpand)
    }

    const fn stores(self) -> usize {
        match self {
            Self::Fill | Self::Copy | Self::DecoderCopy => 1,
            Self::Expand | Self::DecoderExpand | Self::AddressWords => 2,
            Self::AddressBytes => 4,
        }
    }

    /// The mode's family-wide name (T-NGCD-DMA).
    const fn neo(self) -> NeoDmaMode {
        match self {
            Self::Fill => NeoDmaMode::Fill,
            Self::Copy => NeoDmaMode::Copy,
            Self::Expand => NeoDmaMode::Expand,
            Self::DecoderCopy => NeoDmaMode::DecoderCopy,
            Self::DecoderExpand => NeoDmaMode::DecoderExpand,
            Self::AddressWords => NeoDmaMode::AddressWords,
            Self::AddressBytes => NeoDmaMode::AddressBytes,
        }
    }

    const fn clocks(self) -> u64 {
        match self {
            Self::Fill => 4,
            Self::Copy | Self::AddressWords => 8,
            Self::Expand | Self::DecoderCopy => 12,
            Self::DecoderExpand | Self::AddressBytes => 16,
        }
    }
}

pub(super) enum Start {
    Zero,
    Unsupported,
    Unarmed,
    Transfer(Transfer),
}

#[derive(Clone, Copy)]
pub(super) struct Transfer {
    mode: Mode,
    target: DmaTarget,
    address: u32,
    count: u32,
}

impl Transfer {
    pub(super) fn commit(self, memory: &mut Memory, c: &mut Controls, cycle_end: u64) {
        let dma = &mut c.dma;
        let mut target = self.target;
        let mut address = self.address;
        let mut source = dma.addresses[0] as usize;
        let mut dac = c.decoder.transfer.dac;
        let mut count = self.count as usize;
        let stores = self.mode.stores();
        if self.mode.uses_memory_source() && target.block == Some(PROGRAM) {
            let period = target.capacity(); // Program source and destination have equal extents.
            if count >= 2 * period {
                repeat_program_period(
                    &mut memory.ram[PROGRAM],
                    source,
                    target.offset / 2,
                    stores,
                    count / period,
                );
                count %= period;
            }
        } else {
            // These inputs cannot see prior destination writes. Every store
            // earlier than the final destination lap is overwritten.
            let keep = count.min(target.capacity().div_ceil(stores));
            let skip = count - keep;
            count = keep;
            target.skip(skip.wrapping_mul(stores));
            address = address.wrapping_add(
                u32::try_from(skip)
                    .unwrap()
                    .wrapping_mul(2 * u32::try_from(stores).unwrap()),
            );
            source = source.wrapping_add(skip.wrapping_mul(2));
            dac = dac.wrapping_add(u16::try_from((skip & 0x7fff) * 2).unwrap());
        }
        let mut store = |m: &mut Memory, value| target.store(m, value);

        for _ in 0..count {
            match self.mode {
                Mode::Fill => store(memory, dma.fill[0]),
                Mode::Copy | Mode::Expand => {
                    let bytes = memory.ram[PROGRAM].bytes();
                    let index = source & (bytes.len() - 2);
                    let word = u16::from_be_bytes([bytes[index], bytes[index + 1]]);
                    source = source.wrapping_add(2);
                    if matches!(self.mode, Mode::Expand) {
                        store(memory, word.swap_bytes());
                    }
                    store(memory, word);
                }
                Mode::DecoderCopy | Mode::DecoderExpand => {
                    let [hi, lo] = c.decoder.word(&memory.ram[DECODER_RAM], dac);
                    dac = dac.wrapping_add(2);
                    if matches!(self.mode, Mode::DecoderExpand) {
                        store(memory, u16::from(hi));
                    }
                    store(memory, u16::from_be_bytes([hi, lo]));
                }
                Mode::AddressWords => {
                    let [high_hi, high_lo, low_hi, low_lo] = address.to_be_bytes();
                    store(memory, u16::from_be_bytes([high_hi, high_lo]));
                    store(memory, u16::from_be_bytes([low_hi, low_lo]));
                    address = address.wrapping_add(4);
                }
                Mode::AddressBytes => {
                    let [high_hi, high_lo, low_hi, low_lo] = address.to_be_bytes();
                    for word in [
                        [0, high_hi],
                        [high_hi, high_lo],
                        [high_lo, low_hi],
                        [low_hi, low_lo],
                    ] {
                        store(memory, u16::from_be_bytes(word));
                    }
                    address = address.wrapping_add(8);
                }
            }
        }
        if self.mode.uses_decoder() {
            c.decoder.end_transfer();
        }
        dma.busy = false;
        dma.fired = true;
        // A 32-bit count times at most 16 clocks times the 68000 period
        // fits in u64. An unrepresentable release is never reached.
        let charge = u64::from(self.count) * self.mode.clocks() * u64::from(Grid::M68000.get());
        dma.release = Some(later(cycle_end, charge));
    }
}

/// A full source lap repeats the same source/destination walk. Track the
/// original source word and byte-swap parity of every resulting word,
/// including reads of earlier writes, then apply powers of that mapping.
fn repeat_program_period(
    program: &mut MemBlock,
    source: usize,
    dest: usize,
    stores: usize,
    mut laps: usize,
) {
    let words = program.len() / 2;
    let mask = words - 1;
    // A lap maps one entry per physical word, with the low bit carrying
    // byte-swap parity. Two u32 maps and one byte image cap scratch
    // at 10 MiB on the 2 MiB program RAM, regardless of the count.
    let mut map: Vec<u32> = (0..u32::try_from(words).unwrap()).map(|i| i * 2).collect();
    for i in 0..words {
        let value = map[(source / 2 + i) & mask];
        let dest = dest + i * stores;
        if stores == 2 {
            map[dest & mask] = value ^ 1;
        }
        map[(dest + stores - 1) & mask] = value;
    }

    let mut buffer = vec![0; program.len()];
    let mut squared = vec![0; words];
    loop {
        if laps & 1 != 0 {
            for (dst, &entry) in buffer.chunks_exact_mut(2).zip(&map) {
                let offset = (entry & !1) as usize;
                let swap = (entry & 1) as usize;
                dst[0] = program.bytes()[offset + swap];
                dst[1] = program.bytes()[offset + (swap ^ 1)];
            }
            assert!(program.write(0, &buffer));
        }
        laps >>= 1;
        if laps == 0 {
            break;
        }
        for (next, &entry) in squared.iter_mut().zip(&map) {
            *next = map[entry as usize / 2] ^ (entry & 1);
        }
        core::mem::swap(&mut squared, &mut map);
    }
}

/// What an observer is told of a DMA start, read before the start commits (T-NGCD-DMA).
/// The release edge and the start tick are added by the reporting site.
#[derive(Clone, Copy)]
pub(super) struct Provenance {
    pub(super) outcome: NeoDmaOutcome,
    pub(super) mode: Option<NeoDmaMode>,
    pub(super) target: Option<NeoDmaTarget>,
    pub(super) source: NeoDmaSource,
    pub(super) destination: u32,
    pub(super) programmed: u32,
    pub(super) words: u32,
}

impl Start {
    /// The provenance of this start: where the words come from, where they go and how
    /// many. Reads the start, the operand registers and the decoder's transfer latch and
    /// changes nothing (T-NGCD-DMA).
    pub(super) fn provenance(&self, c: &Controls) -> Provenance {
        let dma = &c.dma;
        let mode = Mode::decode(dma.program[0]);
        let [a1, a2] = dma.addresses;
        let source = match mode {
            Some(mode) if mode.uses_memory_source() => NeoDmaSource::Memory { address: a1 },
            Some(mode) if mode.uses_decoder() => NeoDmaSource::Decoder {
                dac: c.decoder.transfer.dac,
                dbc: c.decoder.transfer.dbc,
            },
            _ => NeoDmaSource::Generated,
        };
        let destination = if mode.is_some_and(Mode::uses_memory_source) {
            a2
        } else {
            a1
        };
        let (outcome, target, words) = match self {
            Self::Zero => (NeoDmaOutcome::ZeroCount, None, 0),
            Self::Unsupported => (NeoDmaOutcome::Unsupported, None, 0),
            Self::Unarmed => (NeoDmaOutcome::Unarmed, None, 0),
            Self::Transfer(transfer) => (
                NeoDmaOutcome::Applied,
                Some(transfer.target.neo()),
                transfer.count,
            ),
        };
        Provenance {
            outcome,
            mode: mode.map(Mode::neo),
            target,
            source,
            destination,
            programmed: dma.count,
            words,
        }
    }

    /// What an observer of the event viewer is told of a transfer about to commit: its
    /// target, whether the words come from the decoder, and the word count the commit
    /// will use (T-NEO-DBG4). Reads the start and changes nothing.
    pub(super) fn telemetry(&self) -> Option<(NeoDmaTarget, bool, u32)> {
        let Self::Transfer(transfer) = self else {
            return None;
        };
        Some((
            transfer.target.neo(),
            transfer.mode.uses_decoder(),
            transfer.count,
        ))
    }

    pub(super) fn commit(self, memory: &mut Memory, c: &mut Controls, at: u64) -> Option<Event> {
        c.dma.busy = true;
        match self {
            Self::Zero => None,
            Self::Unsupported => {
                c.dma.busy = false;
                Some(c.dma.rejection(at))
            }
            Self::Unarmed => {
                c.dma.busy = false;
                None
            }
            Self::Transfer(transfer) => {
                transfer.commit(memory, c, at);
                Some(Event::HardwareHypothesis { id: HYPOTHESIS, at })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_state::{MemClass, MemId};

    #[test]
    fn composed_program_laps_match_forward_copy_and_expansion() {
        let start = [
            0x1234_u16, 0x2345, 0x3456, 0x4567, 0x5678, 0x6789, 0x789a, 0x89ab,
        ];
        let count = start.len();
        for stores in [1, 2] {
            for source in 0..count {
                for dest in 0..count {
                    for laps in [2, 3, 5, 17] {
                        let mut reference = start;
                        for i in 0..count * laps {
                            let word = reference[(source + i) % count];
                            if stores == 2 {
                                reference[(dest + i * stores) % count] = word.swap_bytes();
                            }
                            reference[(dest + i * stores + stores - 1) % count] = word;
                        }
                        let mut memory = MemBlock::new(
                            MemId {
                                path: *b"TEST",
                                key: 1,
                            },
                            MemClass::Volatile,
                            count * 2,
                        );
                        for (i, word) in start.into_iter().enumerate() {
                            assert!(memory.set16w(i, word));
                        }
                        repeat_program_period(&mut memory, source * 2, dest, stores, laps);
                        assert_eq!(
                            memory.bytes(),
                            reference.map(u16::to_be_bytes).as_flattened()
                        );
                    }
                }
            }
        }
    }
}
