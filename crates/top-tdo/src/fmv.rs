// SPDX-License-Identifier: MPL-2.0
//! 3DO FMV cartridge, Woody register window, coded video/audio DMA and interrupt service.
//!
//! # Overview
//!
//! Woody exposes the FMV cartridge's 32-bit register window (`0x0340_C000..=0x0340_C038`),
//! routes indirect ROM and CL450 host accesses through `ADDRREG`, streams
//! aligned MADAM words into the CL450 coded input port, and bridges MADAM's
//! `RAMtoEXTERNAL` / `EXTERNALtoRAM` audio DMA channels to
//! [`top_mpeg1_audio::Audio`]. The CL450 reports picture events to Portfolio
//! through the host port while Woody latches its own vertical sync status and
//! peripheral audio interrupt line. No cartridge is installed on the machine bus.
//!
//! # Register map
//!
//! Woody window (`0x0340_C000`), DMA channels \[1–3, 8–11] and Portfolio status word \[6]:
//!
//! ```text
//! 0340_C000     FMVID         R    31:24=0x03, 23=no-ROM, 22:16=type, 15:12=rev, 0=audio
//! 0340_C004     UNC_SYSBITS   R/W  reserved, reads 0
//! 0340_C008     ADDRREG       W    indirect address (ROM byte, or (reg>>1)|(1<<10) for CL450)
//! 0340_C00C     ROMREG        R    cartridge ROM byte in bits 7:0 (<= 2 MiB)
//! 0340_C010/14  FMVCNTL_S/C   R/W  set/clear: 24/23 skip first/last audio halfword,
//!                                  22/21 skip first/last video halfword, 20 SBOF,
//!                                  17 GPIO0, 14 GPIODIR0, 7 video DMA in enable,
//!                                  5/4 audio DMA in/out enable,
//!                                  2/1 audio/FMV reset (write-1 strobes, read 0),
//!                                  0 Woody vertical sync interrupt enable
//! 0340_C018     AUDREG        R/W  indirect audio decoder register (unmodelled, U-3744)
//! 0340_C01C     VIDREG        R/W  indirect CL450 register (low 16 bits) or low DRAM
//! 0340_C020     SIZEREG       R/W  picture width 31:16, height 15:0
//! 0340_C024/28  VID1 / VID2   R/W  sync and border geometry
//! 0340_C02C     LFSRREG       R/W  ROM read sideband latch (effect unknown, U-1077)
//! 0340_C030     FMVSTAT       R/W  bit 0 Woody vertical sync interrupt, write 1 to clear
//! 0340_C034/38  DITHER1/2     R/W  16-bit RGB dither matrices
//! 0330_04D0     RAM to UNCLE       aligned source, byte length minus four
//! 0330_04E0     RAM to EXTERNAL    aligned source, byte length minus four (audio in)
//! 0330_0560     EXTERNAL to RAM    aligned destination, byte length minus four (PCM out)
//! CL450 host word 10          R/W  video interrupt status
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Portfolio sends the payload count to the CL450 before rounding
//!    the DMA range outwards to four-byte boundaries. It selects the
//!    leading and trailing halfwords to omit independently. A zero-byte
//!    write signals a discontinuity and starts no transfer \[1]. The
//!    bridge has a 16-byte video write FIFO \[2]. Confidence:
//!    `official (vendor source)` for the programming sequence and size.
//! 2. Supply bytes in ascending RAM address order. Only payload reaches
//!    the CL450, which applies its own optional byte swap \[4]. The
//!    bridge has no access to the CL450 command queue. Dispatch the
//!    corresponding packet before decoding those bytes (U-3750).
//! 3. Model contract (U-3752). Sample the effective skip bits once per
//!    transfer. Reserve space for all retained halfwords of a word before
//!    accepting it. The next DMA can begin while previous data drains
//!    in order. Each CL450 write is a separate caller-scheduled event.
//! 4. A negative MADAM count means exhaustion (`official`, \[5]). The
//!    caller supplies an effective 32-bit length with the sign extended.
//!    The bridge checks that input without modelling MADAM register masks
//!    or the bus response to a request after exhaustion (U-1037).
//! 5. Portfolio services video interrupts on the peripheral interrupt
//!    line. It reads CL450 host word 10 and releases the chip pin before
//!    clearing that word \[6]. CLIO sees a level on `INT1` bit 2 \[7].
//!    Confidence: `official (vendor source)` for the driver accesses.
//! 6. `FMVID` carries `0x03` in bits `31:24`, `UNC_NOROM` in bit 23 and the
//!    audio decoder vendor in bit 0; `UNC_SYSBITS` reads 0 and Portfolio
//!    writes 0 to it during boot \[2, 8]. `FMVCNTL_S` (`0x10`) sets and
//!    `FMVCNTL_C` (`0x14`) clears written 1-bits; Portfolio reads both
//!    offsets (observing `GPIO1` in driver checks and dumping both words)
//!    and clears `SBOF` (bit 20, set after reset) at init \[2, 6, 8].
//!    Confidence: `official (vendor source)` for the driver accesses and
//!    `SBOF` reset state. Model contracts (U-3742, U-3743): the caller
//!    supplies the initial control word, both `FMVCNTL` offsets return the
//!    latched word, `UNC_SYSBITS` discards writes, and remaining `FMVCNTL`
//!    reset, GPIO, resampling and dither side effects beyond note 12 remain
//!    unmodelled.
//! 7. To read cartridge ROM (up to 2 MiB when `UNC_NOROM` is clear),
//!    Portfolio writes the byte address to `ADDRREG`, writes `address >> 1`
//!    to `LFSRREG` and reads `ROMREG` bits `7:0` without auto-increment
//!    \[8, 9]. Confidence: `official (vendor source)` for the sequence.
//!    `LFSRREG` side effects and out-of-range ROM reads remain open
//!    (U-1077, U-3740); the standalone bridge latches `LFSRREG` and returns
//!    0 when `UNC_NOROM` is set or past the supplied ROM slice.
//! 8. To access a CL450 internal register at byte offset `reg`, Portfolio
//!    writes `(reg >> 1) | (1 << 10)` to `ADDRREG` and reads or writes
//!    `VIDREG` (low 16 bits); low CL450 DRAM reads clear bit 10 \[8].
//!    Confidence: `official (vendor source)` for the address encoding.
//!    Model contract (U-3740): only `ADDRREG` values with bit 10 set and
//!    bits `9:7` and `31:11` clear reach [`top_cl450::Host`]; DRAM reads,
//!    `AUDREG`, offset `0x3c` and offsets `>= 0x40` return
//!    [`BridgeError::UnsupportedAccess`] rather than assuming window
//!    aliasing.
//! 9. `FMVSTAT` bit 0 is Woody's vertical sync interrupt status/clear bit
//!    and `FMVCNTL` bit 0 is its enable; Portfolio clears bit 0 by writing
//!    1 and services CL450 video interrupts on `INT1` bit 2 without setting
//!    `FMVCNTL` bit 0 \[2, 6]. Confidence: `official (vendor source)` for
//!    those driver accesses. Model contracts (U-3743): `FMVSTAT` bit 0
//!    latches while masked and clears only on a write with bit 0 set, and
//!    the standalone bridge asserts its peripheral interrupt line when
//!    either the CL450 pin or an enabled vertical sync status is active.
//! 10. Coded audio input (`RAMtoEXTERNAL`, `0x0330_04E0`) mirrors video
//!     alignment using `FMVCNTL` bits 24 (skip first audio halfword), 23
//!     (skip last audio halfword) and 5 (audio DMA in enable), through a
//!     16-byte Woody audio write FIFO into [`top_mpeg1_audio::Audio`]
//!     \[2, 10]. Confidence: `official (vendor source)` for the control bits,
//!     alignment sequence and FIFO size. See [`AudioPath`] and U-3754 for the
//!     standalone FIFO stall and handoff contracts.
//! 11. Decoded audio output (`EXTERNALtoRAM`, `0x0330_0560`) streams 16-bit
//!     MSB-first stereo PCM (1,152 sample pairs = 4,608 bytes per Layer II
//!     frame) through a 16-byte Woody audio read FIFO gated by `FMVCNTL` bit
//!     4 (audio DMA out enable) \[2, 10, 11]. Portfolio pauses an active read
//!     by clearing bit 4 when waiting for writes and resumes it by setting
//!     bit 4 \[10]. Confidence: `official (vendor source)` for the driver
//!     sequence, 16-bit MSB-first setup and 16-byte FIFO size; see [`AudioPath`],
//!     U-3744 and U-3754 for PCM packing and ring capacity.
//! 12. Audio DMA completions signal CLIO `INT1` bit 6 (`DEXTW`) and bit 7
//!     (`DEXTR`) \[3, 7, 10]. Audio decoder events share `INT1` bit 2
//!     (`PDINT`), cleared in Woody by pulsing `GPIO0` (bit 17) high then low
//!     with `GPIODIR0` (bit 14) set \[10, 11]. For hard audio reset,
//!     Portfolio writes `1` to `FMVCNTL_S` bit 2 (`RESETAUDIO`) without
//!     clearing it (and likewise sets `RESETVIDEO` without clearing it;
//!     bit 1 `RESETFMV` was left unused due to a clock-sync bug) \[2, 8, 11].
//!     Confidence: `official` for CLIO `INT1` assignments,
//!     `official (vendor source)` for the `GPIO0` pulse and set-only reset
//!     writes; [`Woody`] models bits 2 and 1 as self-clearing write-1
//!     strobes consumed by [`Woody::sync_audio_reset`], while exact silicon
//!     readback and timing remain open in U-3743 and U-3754.
//!
//! # Known unknowns
//!
//! - U-1037 — channel-specific MADAM length masks and completion.
//! - U-1077 — `LFSRREG` side effects, absent-slot timeout and variant IDs.
//! - U-3740 — window repetition, DRAM bank bits and unmapped register accesses.
//! - U-3742 — pixel stream format, geometry counters and dither matrices.
//! - U-3743 — DMA request thresholds, reset defaults and control signals.
//! - U-3744 — audio decoder registers (`AUDREG`) and PCM output.
//! - U-3752 — skip latch lifetime and FIFO occupancy during alignment.
//! - U-3754 — audio DMA skip latches, FIFO/ring stall boundaries, reset
//!   polarity and `GPIO0` interrupt clear timing.
//!
//! # References
//!
//! - \[1] The 3DO Company, Portfolio OS, `trapexit/portfolio_os` at
//!   `bee7b0c8e4287083c73cb5497b658880c9e7af8e`, under `src/drivers/fmv/`:
//!   `FMVVideoDriver.c:405-444,458-504,518-540` (write and completion).
//! - \[2] Same revision, `Woody.h:43-88,111-147,177-184` (register layout,
//!   identity, control bits, status and FIFO sizes), `Woody.c:99-127`
//!   (audio and video DMA enables).
//! - \[3] `crates/top-machine-tdo/src/pbus.rs:280-307` (register addresses).
//! - \[4] `crates/top-cl450/src/lib.rs:53-57` (coded input port, note 4).
//! - \[5] `crates/top-madam/src/lib.rs:211-223,803-819` (DMA stack and handoff).
//! - \[6] Same revision as \[1], `CL450.h:82-86`, `CL450.c:911-934,971-975`,
//!   `FMVVideoDriver.c:549-621,666-668` and `Woody.c:139-157`.
//! - \[7] `crates/top-clio/src/lib.rs:257-270` (peripheral and audio DMA interrupts).
//! - \[8] Same revision as \[1], `Woody.c:12-19,55-97,176-285,292-298`
//!   (ROM/audio/video indirect addressing, probe, control readback and setup),
//!   `FMVDriver.c:262` (`FMVCNTL_C` readback), `CL450.c:986` (`FMVCNTL_S`
//!   readback) and `src/app/oper/ramdevice.c:254-260` (boot probe and 2 MiB ROM).
//! - \[9] Same revision as \[1], `FMVROM.c:40-57` (byte-wise ROM word reads).
//! - \[10] Same revision as \[1], `FMVAudioDriver.c:167-177,287-288,636-659,677-680,793-910,933-1094,1182-1184`
//!   (FIFO burst overview, audio DMA setup, alignment, pausing, completion and interrupt handlers).
//! - \[11] Same revision as \[1], `AV110.c:121-127,220-261,374-379,419-433`
//!   (audio reset, 16-bit MSB-first PCM setup and `GPIO0` interrupt clear).

mod audio;
mod bridge;

pub use audio::{
    AUDIO_DMA_IN_INT1_BIT, AUDIO_DMA_OUT_INT1_BIT, AUDIO_READ_FIFO_BYTES, AUDIO_WRITE_FIFO_BYTES,
    AudioDecodeStep, AudioPath, AudioStatus, PCM_RING_SAMPLES,
};
pub use bridge::{BridgeError, MAX_ROM_BYTES, Woody};

use top_cl450::CodedInput;

/// CL450 host memory index used by Portfolio's video interrupt handler (note 5).
pub const VIDEO_INTERRUPT_STATUS: u16 = 10;

const ENABLE: u32 = 1 << 7;
const SKIP_FIRST: u32 = 1 << 22;
const SKIP_LAST: u32 = 1 << 21;
const HALFWORDS: usize = 16 / 2;
const INVALID_LENGTH_BITS: u32 = (1 << 31) | 3; // Exhausted or not word aligned.

/// Woody video write FIFO and the current RAM-to-UNCLE transfer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VideoInput {
    fifo: [[u8; 2]; HALFWORDS],
    head: usize,
    used: usize,
    remaining: u32,
    skip_first: bool,
    skip_last: bool,
}

impl VideoInput {
    /// Begin a write using the effective `FMVCNTL` and sign-extended MADAM
    /// length register (note 4).
    /// Returns the payload byte count for comparison with `NewPacket`.
    /// Busy, disabled, unaligned, exhausted or empty transfers return
    /// `None` without changing the bridge. These are model diagnostics.
    #[must_use]
    pub fn start(&mut self, control: u32, dma_length: u32) -> Option<u32> {
        if self.active() || control & ENABLE == 0 || dma_length & INVALID_LENGTH_BITS != 0 {
            return None;
        }
        let total = dma_length + 4;
        let padding = (control & (SKIP_FIRST | SKIP_LAST)).count_ones() * 2;
        if total == padding {
            return None;
        }
        self.remaining = total;
        self.skip_first = control & SKIP_FIRST != 0;
        self.skip_last = control & SKIP_LAST != 0;
        Some(total - padding)
    }

    /// True until the last RAM word is accepted, even if the FIFO stalls.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.remaining != 0
    }

    /// Accept one RAM word in address order. If idle or short of FIFO
    /// space, return false without consuming any part of the word.
    #[must_use]
    pub fn push(&mut self, [a, b, c, d]: [u8; 4]) -> bool {
        let first = !self.skip_first;
        let second = self.remaining != 4 || !self.skip_last;
        let needed = usize::from(first) + usize::from(second);
        if !self.active() || needed > HALFWORDS - self.used {
            return false;
        }
        if first {
            self.enqueue([a, b]);
        }
        if second {
            self.enqueue([c, d]);
        }
        self.remaining -= 4;
        self.skip_first = false;
        if self.remaining == 0 {
            self.skip_last = false;
        }
        true
    }

    fn enqueue(&mut self, pair: [u8; 2]) {
        self.fifo[(self.head + self.used) % HALFWORDS] = pair;
        self.used += 1;
    }

    /// Offer one halfword at a CL450 write event. An empty bridge or a
    /// full coded input port leaves both FIFOs unchanged.
    #[must_use]
    pub fn transfer(&mut self, input: &mut CodedInput) -> bool {
        if self.used == 0 || !input.push(self.fifo[self.head]) {
            return false;
        }
        self.fifo[self.head] = [0; 2];
        self.head = (self.head + 1) % HALFWORDS;
        self.used -= 1;
        true
    }
}

#[cfg(test)]
mod tests;
