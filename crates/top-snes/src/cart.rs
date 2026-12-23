// SPDX-License-Identifier: MPL-2.0
//! SNES / Super Famicom cartridge bus — `LoROM`, `HiROM`, `ExHiROM` and MSU-1
//! revision 2 (FXPAK profile).
//!
//! # Used in
//!
//! Direct SNES / Super Famicom cartridges, and later cartridge compositions
//! with enhancement devices. The content resolver in `top-cart/src/snes/mod.rs`
//! supplies immutable content, verified board wiring and required device
//! roles. The base milestone admits plain ROM and SRAM boards with matched
//! CIC. MSU-1 is a subsequent device cut (#932) \[1].
//!
//! # Overview
//!
//! The cartridge decodes CPU A-bus transactions and supplies a selected ROM,
//! writable SRAM, or a register/device effect. Board wiring chooses address
//! lines and mirrors. The console owns WRAM, I/O, bus timing and the value
//! returned when no device drives the bus. MSU-1 adds an opaque byte stream
//! and 44,100 Hz stereo PCM, on the emulated timeline. It feeds an independent
//! channel into the deterministic mix with S-DSP \[1]\[2]\[3]\[4]\[5].
//!
//! # Register / port map
//!
//! Banks and offsets below are hexadecimal and inclusive. `b` is the CPU
//! bank, `a` its 16-bit offset. Cartridge selection precedes physical
//! mirroring. Board rows can restrict or add selects as described below.
//!
//! ```text
//! Board / function          CPU banks : offset                      Linear byte address before mirroring
//! LoROM ROM upper           00–7D,80–FF : 8000–FFFF                 (b & 7F) * 8000 + (a & 7FFF)
//! LoROM optional ROM lower  40–7D,C0–FF : 0000–7FFF                 same, only where PCB selects ROM
//! LoROM split SRAM          70–7D,F0–FF : 0000–7FFF                 (b & 0F) * 8000 + (a & 7FFF)
//! LoROM full SRAM           70–7D,F0–FF : 0000–FFFF                 (b & 0F) * 10000 + a, PCB may ignore A15
//! HiROM ROM                 00–3F,80–BF : 8000–FFFF                 (b & 3F) * 10000 + a
//!                           40–7D,C0–FF : 0000–FFFF                 same
//! HiROM SRAM                20–3F,A0–BF : 6000–7FFF                 (b & 1F) * 2000 + (a & 1FFF)
//! ExHiROM ROM first part    C0–FF : 0000–FFFF,80–BF : 8000–FFFF     (b & 3F) * 10000 + a
//! ExHiROM ROM upper part    40–7D : 0000–FFFF,00–3F : 8000–FFFF     400000 + (b & 3F) * 10000 + a
//! ExHiROM SRAM (LJ3M/R)      80–BF : 6000–7FFF                       (b & 3F) * 2000 + (a & 1FFF)
//! ```
//!
//! MSU-1 claims only $2000–$2007 in banks $00–3F/$80–BF with this
//! device attached. CPU accesses and valid A-bus DMA see the same effects in bus
//! order. A fixed-address DMA source at $2001 consumes one byte per
//! transferred byte \[8]. Signature reads are constant even during seek. Status low
//! three bits are revision 2, all other bits are defined. Register
//! fields are consensus \[2]\[3]\[4] and documented by the FXPAK
//! reference firmware/FPGA (official for that device \[5]).
//!
//! ```text
//! Address   Read                                Write
//! $2000     7 data busy, 6 audio busy,           Data seek latch bits 7:0
//!           5 repeat, 4 playing, 3 track error,
//!           2:0 revision (010)
//! $2001     Data byte, then advance on success  Data seek latch bits 15:8
//! $2002     'S'                                 Data seek latch bits 23:16
//! $2003     '-'                                 Bits 31:24 and commit seek
//! $2004     'M'                                 Track latch bits 7:0
//! $2005     'S'                                 Track bits 15:8 and select
//! $2006     'U'                                 Volume 0–255 (0 silent, 255 unity)
//! $2007     '1'                                 bit 0 play, 1 repeat, 2 save resume point
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Board-select rules.** Map read-only ROM and writable RAM once per
//!    transaction. ROM writes leave the image unchanged. SRAM aliases
//!    address the same bytes and dirty the same persistent extent when
//!    battery-backed. A ROM-only PCB has no SRAM response. $7E/$7F are
//!    console WRAM. Low-bank WRAM/I/O remains console-owned. The core
//!    takes explicit decode flags from the profile rather than parsing
//!    a header at runtime \[1]. Base upper ROM maps are consensus
//!    \[2]\[3]. Example profile differences:
//!
//!    - SHVC-1A0N has `LoROM` lower mirrors in $40–7D/$C0–FF and no SRAM
//!      (consensus \[3]\[7], U-1572). Mesen2's generic
//!      `LoROM` map omits lower mirrors. Its default fallback remains
//!      upper ROM only when a specific decode is unavailable.
//!    - SHVC-1A1B and early SHVC-1A3B revisions select the full SRAM
//!      aperture, including $70:8000. SHVC-1A1M and SHVC-1A3B-20
//!      select lower-half SRAM and leave the upper half to ROM. Early
//!      1A1B and 1A3B rows also restrict upper ROM to $00–1F/$80–9F
//!      (consensus \[3]\[7]). Generic Mesen2 uses full aperture below
//!      2 MiB and split at or above 2 MiB (single-source \[2]). Use this
//!      only for the plain header fallback, with explicit wiring winning.
//!    - SHVC-1J0N is `HiROM` with no SRAM. SHVC-1J1M, 1J3B, 1J3M and
//!      1J5M expose the `HiROM` SRAM window (consensus \[2]\[3]).
//!    - SHVC-LJ3M-01 (Tales of Phantasia) selects only $80–BF for
//!      `ExHiROM` SRAM. Bank $00 vectors lie in the extended part and bank
//!      $80 vectors lie in the first part. Use Mesen2 strict board
//!      mappings for the reference. Its optional $20–3F compatibility
//!      mirror is outside this board, and ares's generic ExHiROM-RAM
//!      description includes it even though its named LJ3M row does
//!      not (consensus on the named board \[2]\[3]). `ExHiROM` without SRAM
//!      leaves the aperture unclaimed. SHVC-LJ3R-01 uses the same ROM
//!      halves and $80–BF SRAM aperture, with S-RTC in $2800–2FFF
//!      (single-source board survey \[7]). U-1573 tracks RTC aliases
//!      within that page.
//!
//! 2. **Physical mirroring.** Power-of-two memory ignores excess address
//!    bits. For a conventional binary-decoded non-power-of-two ROM,
//!    preserve the populated lower power-of-two segment. Above it,
//!    mirror the remaining populated tail to fill that segment's
//!    span, applying the same rule recursively inside the tail.
//!    Ignore higher bits beyond the resulting mirrored span. Thus 3 MiB
//!    aliases $300000 to $200000 and 6 MiB aliases $600000 to $400000.
//!    This is consensus for those extents \[2]\[3]. ares folds recursively,
//!    while Mesen2 maps in 4 KiB pages and repeats the part beyond the
//!    lower power-of-two with its page-level behavior. Unusual extents
//!    need a reviewed recipe (U-1572). SRAM wraps to its installed power
//!    of two within its select aperture. In `HiROM` an 8 KiB part mirrors
//!    in every selected bank, but a 32 KiB part advances across four
//!    banks before repeating. The $80–BF `ExHiROM` window likewise
//!    starts at bank $80. No modulo operation applies to empty memory.
//!
//! 3. **`ExLoROM` (research only).** The reference map keeps the `LoROM`
//!    32 KiB bank stride. Upper windows in $80–FF start at ROM offset
//!    0 and upper windows in $00–7D start at $400000. WRAM absorbs
//!    $7E/$7F. The extended Lo-style header is at $407FC0. SRAM is a
//!    board choice, independent of the ROM mapping. ares and Mesen2
//!    agree on this general ROM split (consensus \[2]\[3]). No verified
//!    milestone-1 board is bound to this profile (D8, U-1579). An image
//!    needing these selects gives a typed unsupported mapper result.
//!
//! 4. **MSU-1 media binding.** Bind the cartridge identity, an optional
//!    data object and a map of track number to exact content digest and
//!    extent before constructing the device (D7 \[1]). Discovery uses
//!    `<stem>.msu` and `<stem>-<n>.pcm` in the same resolved namespace,
//!    with the unsigned 16-bit track number as unpadded decimal. Resolve
//!    names once. Aliases or conflicting file candidates require an
//!    explicit manifest choice. A data file is an opaque byte array up
//!    to 2^32 bytes, with byte offsets starting at zero. An audio-only
//!    FXPAK pack can supply a zero-byte `.msu` marker. `TopEmu` also accepts
//!    an explicit audio-only manifest with empty data and bound tracks.
//!    A matching PCM filename by itself does not activate the device.
//!    Mesen2 also discovers a generic `msu1.rom` with `track-<n>.pcm`
//!    (single-source \[2]); the profile here binds named assets. The
//!    signed stereo PCM stream starts with ASCII `MSU1`, then a U32 LE
//!    loop frame index, then interleaved S16 LE L/R pairs at 44,100 Hz.
//!    The loop byte address is 8 + 4 × index. Require at least one full
//!    frame and a whole-frame extent. Invalid PCM is a track error and
//!    a content diagnostic when the invalid track was explicitly bound.
//!    Reject a loop offset at or beyond the frame count at manifest
//!    validation (U-1582). Format evidence is consensus \[2]\[3]\[4]\[5].
//!
//! 5. **Seek and track readiness.** The first three seek writes change a
//!    latch only. $2003 commits all four bytes and replaces the live
//!    cursor. An in-range data read returns one byte, consuming it.
//!    At or beyond EOF, with empty data, or while busy the data port
//!    returns zero and consumes nothing. A seek back into range restores
//!    normal reads. Seek offsets and stream lengths are compared without
//!    32-bit wrap at the end of a 4 GiB object. The first track write
//!    changes only the low latch. $2005 commits the selector. Seek and
//!    selection each have an independent request and completion.
//!    Completion resolves ready or missing from immutable media.
//!    Mesen2, ares and bsnes expose immediate readiness (consensus
//!    \[2]\[3]\[4]). The starting deterministic profile therefore
//!    completes both requests at their writing bus transaction before
//!    the next guest access. Busy bits read clear after that transaction.
//!    FXPAK FPGA asserts busy on the high-byte strobe and clears it when
//!    firmware prepares buffers (official \[5], U-1580). Any later
//!    nonzero model requires an evidenced emulated deadline. A busy
//!    audio port ignores control writes. An implementation with a
//!    pending seek must save that request and its deadline. Host reads
//!    may stall the host before an emulated effect and may report a
//!    frontend I/O error. Host completion and output callback timing
//!    cannot change guest status, ordered effects, or emulated time
//!    (D7). Debugger peeks never consume media or perform a transfer.
//!
//! 6. **Playback and resume.** At power, seek and track latches, live data
//!    cursor and volume start at zero. Track 0 is prepared, with the
//!    error flag set if absent, playback stopped and no saved resume
//!    point (FXPAK/ares/bsnes profile \[3]\[4]\[5]). On selection, stop
//!    prior playback and clear repeat. Start the selected track at its
//!    first frame or a matching saved cursor, consuming that matching
//!    entry once. An unmatched track leaves the saved entry intact.
//!    Missing tracks set bit 3, clear playing, and stay silent.
//!    Control writes while audio is busy or missing have no effect.
//!    Otherwise $2007 controls play and repeat. Stopping without bit 2
//!    pauses the current cursor. Stopping with bit 2 additionally saves
//!    a single (track, next frame) entry for later reselection. Play
//!    takes precedence over save-resume, including when both bits are set.
//!    Repeat and save-resume may both be set with play clear. Upper
//!    control bits have no effect. Successful track selection clears
//!    a previous missing flag. ares/bsnes and FXPAK corroborate the
//!    track-change clearing and one-entry design \[3]\[4]\[5]. For the
//!    FXPAK profile, apply the ready/error gate from ares/bsnes.
//!    Mesen2 starts volume at 100, starts with unpaused flags, and
//!    retains play/repeat on selection until its mixer updates state.
//!    Its resume point is a reader offset and FXPAK v1.12.0 saves a
//!    buffered file position. This profile saves the guest-visible frame
//!    cursor (U-1581), independent of buffering \[2]\[5].
//!
//! 7. **EOF, volume and composition.** A repeat stream jumps to the loop
//!    frame at its next sample edge after the final frame, with continuous
//!    ordering and no injected sample. A one-shot clears playing when
//!    the final frame is consumed and rewinds the cursor to frame 0 for
//!    a subsequent play. EOF and pause do not set track error. Mesen2
//!    can report EOF after a resampling batch. ares/bsnes clear playing
//!    from the sample clock, rewind on EOF, and can output a silent
//!    frame at a loop boundary. The chosen native-edge contract follows
//!    the FXPAK intent to fill remaining samples from the loop point,
//!    with exact status-edge timing an emulated profile decision
//!    (U-1582) \[2]\[3]\[4]\[5].
//!
//!    Read PCM on exact 44,100 Hz edges, including when muted. Scale
//!    each channel by volume / 255, and resample stereo into the same
//!    deterministic 48 kHz output timeline as S-DSP. Add scaled MSU-1
//!    PCM after native S-DSP mixing on each channel, with wide
//!    accumulation and one final output saturation. The S-DSP mute gate
//!    also silences MSU output in this profile, with playback still
//!    advancing (consensus emulator behavior \[2]\[3]\[4]). Gain and
//!    analog mute routing of physical boards remain U-1583.
//!
//!    Coexistence is a resolved capability. MSU-1 can accompany plain
//!    boards and independently supported enhancements when the complete
//!    profile has compatible selects. Known FXPAK builds include DSP,
//!    Cx4, GSU, OBC1, S-DD1, SA-1 and SGB combinations. Firmware/model
//!    and FPGA resource limits vary. This list is evidence of physical
//!    combinations only, and `TopEmu` enables one when its board and each
//!    device are implemented and the windows are verified. No overlay
//!    may silently take conflicting addresses, and MSU-1 cannot stand
//!    in for required coprocessor firmware. Unknown combinations are
//!    reported before launch (U-1584) \[1]\[5]\[6].
//!
//! 8. **Deterministic state.** An exact cut retains active cartridge
//!    wiring identity and mutable device state, including durable SRAM,
//!    the MSU latches and cursors, track error/play/repeat, gain, resume
//!    entry and sample/resampler phase. Any active guest deadline is
//!    part of the cut. Host file handles, read-ahead buffers and
//!    worker state are derived from immutable media and are excluded.
//!    Restore checks exact content identity and reconstructs the stream
//!    at the saved cursor. No side effect happens merely by rebinding.
//!    The savestate implementation must apply the project's identity
//!    rules separately from durable battery data \[1]\[2]\[3].
//!
//! # Known unknowns
//!
//! - U-1572 — `LoROM` select aliases and irregular physical ROM mirroring.
//! - U-1573 — S-RTC aliases within the SHVC-LJ3R register aperture.
//! - U-1579 — provenance of physical `ExLoROM` wiring.
//! - U-1580 — FXPAK busy windows and reads outside ready data.
//! - U-1581 — FXPAK resume cursor and short-reset behavior.
//! - U-1582 — bad loop offsets and exact EOF/loop timing on FXPAK.
//! - U-1583 — FXPAK analog mix, gain and mute routing.
//! - U-1584 — FXPAK board/firmware capability matrix.
//!
//! # References
//!
//! 1. `TopEmu` [M-SNES decisions](https://github.com/Tower-of-Power/topemu/issues/651),
//!    particularly D1, D3, D6–D8, D11 and [MSU-1 cut](https://github.com/Tower-of-Power/topemu/issues/932).
//! 2. `SourMesen`, Mesen2 `20ba206cef5ba207c21203176d02cb9f43dda9fb`,
//!    <https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb>.
//!    `Core/SNES/BaseCartridge.cpp:418–505`, `Core/SNES/MemoryMappings.cpp:6–25`,
//!    `Core/SNES/SnesMemoryManager.cpp:44–61`, `Core/SNES/RegisterHandlerB.cpp:36–43,74–82`,
//!    `Core/SNES/Coprocessors/MSU1/Msu1.cpp:9–43,51–153`,
//!    `Core/SNES/Coprocessors/MSU1/Msu1.h:24–39`, `Core/Shared/Audio/PcmReader.cpp:18–56,77–143`.
//! 3. ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`,
//!    <https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558>.
//!    `mia/Database/Super Famicom Boards.bml:115–160,283–314,547–554,706–745,794–832`,
//!    `ares/sfc/memory/inline.hpp:1–14`, `ares/sfc/cartridge/load.cpp:541–546`,
//!    `ares/sfc/coprocessor/msu1/msu1.cpp:4–167`.
//! 4. Near, bsnes v115 `8e80d2f8a43e34a82931e25143b279e5fbcfaedc`,
//!    [MSU-1 behavior](https://github.com/bsnes-emu/bsnes/blob/v115/bsnes/sfc/coprocessor/msu1/msu1.cpp)
//!    `bsnes/sfc/coprocessor/msu1/msu1.cpp:21–48,59–179`.
//! 5. ikari / project sd2snes, FXPAK firmware v1.12.0
//!    `d3cf84be83c8353834f438026cb94dedb7be019c`,
//!    <https://github.com/mrehkopf/sd2snes/tree/v1.12.0>.
//!    `verilog/sd2snes_base/msu.v:92–101,144–212`,
//!    `src/msu1.c:100–142,156–260,263–299,377–447`. Part combinations
//!    evidenced by the MSU interfaces in the `verilog/sd2snes_*` board builds.
//! 6. project sd2snes, [cartridge features and model limits](https://sd2snes.de/blog/features).
//! 7. Kris Bleakley, [Printed Circuit Boards](https://www.crazysmart.net.au/kindred/files/pcbs.pdf),
//!    PDF pages 2, 6–7 and 47–48 (1A0N, 1A1B, 1A3B, LJ3M and LJ3R surveys).
//! 8. `SNESdev`, [DMA registers](https://snes.nesdev.org/wiki/DMA), A-bus/DMA addressing.
//!
//! Stage 1 author: gpt-6.2-sol. Source-only comparison on stock clock models,
//! with strict Mesen2 board decode selected for this comparison. No runtime
//! captures or vendor-source exposure. MAME loader comparison is in the
//! content spec. snes9x was reserved for black-box use and no observation
//! was collected. The author is excluded from implementing #932 and the
//! corresponding cartridge loader cuts.
//!
//! ## Fixture list
//!
//! - `LoROM` with tagged 32 KiB chunks: $00:8000/$80:8000 read chunk 0,
//!   $01:8000 reads chunk 1, and $40:0000 is claimed only on the lower
//!   ROM mirror profile, where it equals $40:8000. $7E remains console WRAM.
//! - With `LoROM` 8 KiB SRAM, write $70:0005, read the same value at
//!   $F0:2005, and verify $70:8005 is ROM on a split profile and SRAM
//!   on the full profile. Save/reopen one battery extent across aliases.
//! - `HiROM` $00:8000/$40:8000/$80:8000/$C0:8000 all read offset $008000.
//!   Write $20:6005 and see it via $A0:6005. A 32 KiB SRAM probe sees
//!   distinct $20 and $21 values and a mirror at $24. $1F:6005 remains
//!   outside the SRAM select. An 8 KiB part aliases in every selected bank.
//! - `ExHiROM` 6 MiB: $00:FFC0 reads $40FFC0, $80:FFC0 reads $00FFC0,
//!   and $60:0000 aliases $40:0000 at file offset $400000. On the named
//!   SRAM board $80 and $A0 SRAM windows alias for 8 KiB. $20:6000 is
//!   unclaimed. On an SRAM-less row the $80 SRAM window is unclaimed.
//! - MSU-1 synthetic track 0 present: post-power status $02 and signature
//!   S-MSU1 in both bank groups. $2000–$2002 seek writes leave the live
//!   cursor alone, $2003 applies the seek, next status reads busy clear.
//!   Observe consecutive bytes, zero at EOF, and the same bytes again
//!   after seeking back. Fixed-address DMA from $2001 transfers the same
//!   sequence. Empty streams read zero and debugger peeks preserve cursors.
//! - Select missing track $1234 with the high byte last. Observe $0A
//!   and ignored play writes. Select a valid track and observe $02,
//!   play+repeat gives $32, and selecting a different track clears both
//!   flags. One-shot playback gives $12, then $02 at completion.
//! - For a three-frame track with loop index one, repeat yields frames
//!   0,1,2,1,2. Stop with resume after consuming frame 0, select another
//!   track, reselect the saved track and play from frame 1. A second
//!   reselection starts at frame 0. Check unity, mute, stereo placement,
//!   saturating sum, and a save/load cut between sample edges.
//! - At an identical cut, substitute a ready buffer and an artificially
//!   stalled provider. Compare the same register/effect sequence and
//!   audio stream after the host resumes. Repeat with empty data and
//!   a supported chip combination.

use super::chips::{
    cx4, misc,
    superfx::{self, Attachment, GsuBus},
};
use alloc::boxed::Box;
pub use top_cart::snes::{GsuRevision, Mapper, NecBusMap, NecBusTarget};
use top_gsu::GsuScalars;
use top_state::{MemBlock, MemClass, MemId};

/// Resolved physical cartridge region selected by an A-bus address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Select {
    Rom(usize),
    Sram(usize),
}

pub struct Cartridge {
    pub rom: Box<[u8]>,
    pub sram: MemBlock,
    pub mapper: Mapper,
    pub nec_bus: Option<NecBusMap>,
    pub gsu: Option<Attachment>,
    /// Session-side Game Genie ROM read patches (never serialized).
    pub cheats: top_cheats::Patches,
}

impl Cartridge {
    pub fn new(mapper: Mapper, rom: Box<[u8]>, sram: usize) -> Self {
        Self::new_with_nec(mapper, rom, sram, None)
    }

    pub fn new_with_nec(
        mapper: Mapper,
        rom: Box<[u8]>,
        sram: usize,
        nec_bus: Option<NecBusMap>,
    ) -> Self {
        Self {
            rom,
            sram: MemBlock::new(
                MemId {
                    path: [0; 4],
                    key: 2,
                },
                if matches!(
                    mapper,
                    Mapper::SuperFx { battery: false, .. } | Mapper::Sa1 { battery: false }
                ) {
                    MemClass::Volatile
                } else {
                    MemClass::Durable
                },
                sram,
            ),
            mapper,
            nec_bus,
            gsu: match mapper {
                Mapper::SuperFx { revision, .. } => Some(Attachment::new(revision)),
                _ => None,
            },
            cheats: top_cheats::Patches::new(),
        }
    }

    #[must_use]
    pub fn nec_target(&self, address: u32) -> Option<NecBusTarget> {
        self.nec_bus.and_then(|bus| bus.decode(address))
    }

    pub fn iram_is_battery(&self) -> bool {
        matches!(self.mapper, Mapper::Sa1 { battery: true }) && self.sram.is_empty()
    }

    #[inline]
    pub fn read_rom(&self, address: u32, offset: usize) -> Option<u8> {
        let byte = self.rom.get(offset).copied()?;
        if self.cheats.rom_is_empty() {
            Some(byte)
        } else {
            Some(
                self.cheats
                    .rom_byte(address & 0xff_ffff, byte)
                    .unwrap_or(byte),
            )
        }
    }

    #[inline]
    pub fn cheats_empty(&self) -> bool {
        self.cheats.rom_is_empty()
    }

    /// Fast side-effect-free ROM lookup for boards with a fixed ROM map and
    /// non-conflicting Super FX reads (returns `None` for SRAM, I/O, a chip
    /// window, cheats, or a board that switches its ROM banks).
    #[inline]
    pub fn read_plain_rom(&self, address: u32, gsu: Option<&GsuScalars>) -> Option<u8> {
        if self.nec_target(address).is_some() || !self.cheats.rom_is_empty() || self.rom.is_empty()
        {
            return None;
        }
        let [lo, hi, bank, _] = address.to_le_bytes();
        let offset = usize::from(u16::from_le_bytes([lo, hi]));
        let bank = usize::from(bank);
        if matches!(bank, 0x7e | 0x7f) {
            return None;
        }
        if let Mapper::SuperFx { revision, .. } = self.mapper {
            if gsu.is_some_and(GsuScalars::rom_conflict) {
                return None;
            }
            return match superfx::host_select(revision, address, self.rom.len(), self.sram.len())? {
                Select::Rom(idx) => self.rom.get(idx).copied(),
                Select::Sram(_) => None,
            };
        }
        let upper = offset >= 0x8000;
        let full = bank & 0x40 != 0;
        let raw = match self.mapper {
            Mapper::LoRom {
                lower_rom,
                full_sram,
            } => {
                if bank & 0x7f >= 0x70 && (!upper || full_sram) && !self.sram.is_empty() {
                    return None;
                }
                if upper || (full && lower_rom) {
                    (bank & 0x7f) * 0x8000 + (offset & 0x7fff)
                } else {
                    return None;
                }
            }
            Mapper::HiRom => {
                if bank & 0x60 == 0x20
                    && (0x6000..0x8000).contains(&offset)
                    && !self.sram.is_empty()
                {
                    return None;
                }
                if full || upper {
                    (bank & 0x3f) * 0x10000 + offset
                } else {
                    return None;
                }
            }
            Mapper::ExHiRom => {
                if (0x80..0xc0).contains(&bank)
                    && (0x6000..0x8000).contains(&offset)
                    && !self.sram.is_empty()
                {
                    return None;
                }
                if full || upper {
                    (bank & 0x3f) * 0x10000 + offset + if bank < 0x80 { 0x40_0000 } else { 0 }
                } else {
                    return None;
                }
            }
            Mapper::Obc1 { .. } | Mapper::St018 | Mapper::Cx4 { .. } => {
                return match select(self.mapper, self.rom.len(), self.sram.len(), address)? {
                    Select::Rom(idx) => self.rom.get(idx).copied(),
                    Select::Sram(_) => None,
                };
            }
            _ => return None,
        };
        let len = self.rom.len();
        let idx = if len.is_power_of_two() {
            raw & (len - 1)
        } else {
            mirror(raw, len)
        };
        self.rom.get(idx).copied()
    }

    pub fn select(&self, address: u32) -> Option<Select> {
        if self.nec_target(address).is_some() {
            return None;
        }
        let ram_len = if matches!(self.nec_bus, Some(NecBusMap::Seta)) {
            0
        } else {
            self.sram.len()
        };
        select(self.mapper, self.rom.len(), ram_len, address)
    }

    pub fn gsu_bus(&self) -> Option<GsuBus<'_, &MemBlock, &MemBlock>> {
        Some(GsuBus {
            rom: &self.rom,
            ram: &self.sram,
            cache: &self.gsu.as_ref()?.cache,
        })
    }

    pub fn gsu_bus_mut(&mut self) -> Option<GsuBus<'_, &mut MemBlock, &mut MemBlock>> {
        Some(GsuBus {
            rom: &self.rom,
            ram: &mut self.sram,
            cache: &mut self.gsu.as_mut()?.cache,
        })
    }

    pub fn write_sram(&mut self, offset: usize, data: u8) {
        if matches!(self.mapper, Mapper::Obc1 { .. }) {
            misc::obc1_write(&mut self.sram, offset, data);
        } else {
            let wrote = self.sram.set(offset, data);
            debug_assert!(wrote);
        }
    }

    pub fn read(&self, address: u32, gsu: Option<&GsuScalars>) -> Option<u8> {
        match self.select(address)? {
            Select::Rom(offset) => {
                if gsu.is_some_and(GsuScalars::rom_conflict) {
                    let [lo, ..] = address.to_le_bytes();
                    return Some(superfx::ROM_CONFLICT[usize::from(lo & 15)]);
                }
                self.read_rom(address, offset)
            }
            Select::Sram(offset) if matches!(self.mapper, Mapper::Obc1 { .. }) => {
                misc::obc1_read(&self.sram, offset)
            }
            Select::Sram(offset) => {
                if gsu.is_some_and(GsuScalars::ram_conflict) {
                    Some(0)
                } else {
                    self.sram.bytes().get(offset).copied()
                }
            }
        }
    }
}

pub fn select(mapper: Mapper, rom_len: usize, sram_bytes: usize, address: u32) -> Option<Select> {
    let [lo, hi, bank, _] = address.to_le_bytes();
    let offset = usize::from(u16::from_le_bytes([lo, hi]));
    let upper = offset >= 0x8000;
    let bank = usize::from(bank);
    let full = bank & 0x40 != 0;
    if matches!(bank, 0x7e | 0x7f) {
        return None;
    }
    if let Mapper::SuperFx { revision, .. } = mapper {
        return superfx::host_select(revision, address, rom_len, sram_bytes);
    }
    if let Mapper::Cx4 { two_rom } = mapper {
        return cx4::rom_offset(two_rom, rom_len, address).map(Select::Rom);
    }
    if let Some(raw) = misc::static_sram(mapper, address) {
        return (sram_bytes != 0).then(|| Select::Sram(raw % sram_bytes));
    }
    let sram = match mapper {
        Mapper::St018 if bank & 0x7f >= 0x70 => Some(offset),
        Mapper::LoRom { full_sram, .. } if bank & 0x7f >= 0x70 && (!upper || full_sram) => {
            let stride = if full_sram { 0x10000 } else { 0x8000 };
            Some((bank & 0x0f) * stride + offset)
        }
        Mapper::HiRom if bank & 0x60 == 0x20 && (0x6000..0x8000).contains(&offset) => {
            Some((bank & 0x1f) * 0x2000 + (offset & 0x1fff))
        }
        Mapper::ExHiRom | Mapper::SharpRtc
            if (0x80..0xc0).contains(&bank) && (0x6000..0x8000).contains(&offset) =>
        {
            Some((bank & 0x3f) * 0x2000 + (offset & 0x1fff))
        }
        _ => None,
    };
    if let Some(raw) = sram.filter(|_| sram_bytes != 0) {
        return Some(Select::Sram(raw & (sram_bytes - 1)));
    }
    let raw = match mapper {
        Mapper::St018 if upper || (0x40..=0x6f).contains(&(bank & 0x7f)) => {
            (bank & 0x7f) * 0x8000 + (offset & 0x7fff)
        }
        Mapper::Sgb { .. } if upper || full => (bank & 0x7f) * 0x8000 + (offset & 0x7fff),
        Mapper::LoRom { .. } | Mapper::Obc1 { .. }
            if upper
                || full
                    && matches!(
                        mapper,
                        Mapper::LoRom {
                            lower_rom: true,
                            ..
                        }
                    ) =>
        {
            (bank & 0x7f) * 0x8000 + (offset & 0x7fff)
        }
        Mapper::HiRom if full || upper => (bank & 0x3f) * 0x10000 + offset,
        Mapper::ExHiRom | Mapper::SharpRtc if full || upper => {
            (bank & 0x3f) * 0x10000 + offset + if bank < 0x80 { 0x40_0000 } else { 0 }
        }
        _ => return None,
    };
    (rom_len != 0).then(|| Select::Rom(mirror(raw, rom_len)))
}

/// Fold binary-decoded tails before selecting the physical byte (cart §2).
pub fn mirror(mut address: usize, mut len: usize) -> usize {
    address &= len.next_power_of_two() - 1;
    let mut base = 0;
    while address >= len {
        let half = len.next_power_of_two() / 2;
        base += half;
        len -= half;
        address = (address - half) & (len.next_power_of_two() - 1);
    }
    base + address
}
