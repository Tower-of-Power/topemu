// SPDX-License-Identifier: MPL-2.0
//! Sony PlayStation sound chip (SPU).
//!
//! # Used in
//!
//! - The first Sony PlayStation, every console model. Later boards hold it
//!   in one package with the CD-ROM controller; the behaviour described
//!   here is the same for both.
//!
//! # Overview
//!
//! The chip mixes 24 voices, the sound of the disc drive and a digital
//! input of the expansion port into a stereo signal of 44,100 samples per
//! second. The voices play compressed samples from 512 KiB of sound
//! memory, which only the chip can address. A reverberation unit works in
//! a part of that memory at half the sample rate \[1].
//!
//! One call of [`Spu::step`] is one sample, 768 system clocks. The machine
//! owns sound memory and the clock. The hardware does its work spread over
//! the 768 clocks; here all of it happens at once (`choice`, as in \[2]).
//!
//! Evidence labels: `doc (psx-spx)` is the community hardware
//! specification \[1], and everything below carries it unless a line says
//! otherwise. `single-source (Mednafen)` is the reference emulator \[2],
//! `single-source (DuckStation)` is \[3], `consensus` is both.
//!
//! # Register / port map
//!
//! Halfword registers from `0x1f80_1c00`. A byte write to an odd address
//! is ignored, and one to an even address stores 16 bits; the board does
//! that.
//!
//! | Offset | Register |
//! |---|---|
//! | `000 + 16n` | voice n: volume left, volume right, pitch, start address, two envelope registers, present envelope level, repeat address |
//! | `180`, `182` | main volume |
//! | `184`, `186` | reverb output volume |
//! | `188`, `18a` | key on, one bit per voice |
//! | `18c`, `18e` | key off |
//! | `190`, `192` | pitch modulation by the voice before |
//! | `194`, `196` | noise in place of samples |
//! | `198`, `19a` | voice also goes to the reverb unit |
//! | `19c`, `19e` | voice reached an end flag; read only |
//! | `1a2` | start of the reverb work area; also sets its present address |
//! | `1a4` | watched address |
//! | `1a6` | transfer address; an internal copy counts up |
//! | `1a8` | transfer data, a queue of 32 halfwords |
//! | `1aa` | control |
//! | `1ac` | memory size; the value for the console is 4 |
//! | `1ae` | status; read only |
//! | `1b0`, `1b2` | volume of the disc input |
//! | `1b4`, `1b6` | volume of the expansion input |
//! | `1b8`, `1ba` | present main volume |
//! | `1c0`..`1fe` | reverb settings |
//! | `200 + 4n` | voice n: present volume left and right |
//! | `260`..`27e` | no function, keep their value |
//! | `280`..`3fe` | read `0xffff` (`single-source (Mednafen)`) |
//!
//! All addresses in registers count units of 8 bytes.
//!
//! Control: 15 voices on, 14 not muted, 13..10 noise shift, 9..8 noise
//! step, 7 reverb writes, 6 interrupt, 5..4 transfer mode (stop, queue,
//! DMA write, DMA read), 3 and 2 expansion and disc to the reverb unit, 1
//! and 0 expansion and disc on.
//!
//! Status: 5..0 control bits as applied at the last sample, 6 interrupt, 7
//! DMA request, 8 DMA write request, 9 DMA read request, 10 the queue is
//! being written, 11 second half of the capture buffers.
//!
//! # Behaviour and quirks
//!
//! 1. **Interrupt.** An access to the watched address sets the request.
//!    Clearing control bit 6 clears it. Voices, the capture buffers, the
//!    reverb unit and transfers count. The transfer address is also
//!    compared when it, the watched address or the control register is
//!    written (`consensus`). A voice also matches when the watched address
//!    is the start of the block it reads, and keeps matching while its
//!    decoder rests (`single-source (Mednafen)`).
//! 2. **Transfers.** The queue is written to memory at the next sample in
//!    which mode 1 is in force. A halfword that finds it full is lost
//!    (`choice`). DMA words go to and from memory at once in any mode, and
//!    the request does not wait for the queue (`choice`, as in \[2]).
//!    Memory size values other than 4 change nothing here (`choice`).
//! 3. **Key on and off** are taken at the next sample, and a second write
//!    before that replaces the first (`single-source (Mednafen)`). Key on
//!    clears the envelope, the filter and the end bit. The voice stays
//!    where it is for four more samples, and a key off in the first two of
//!    them is ignored (`single-source (Mednafen)`).
//! 4. **Blocks** have 16 bytes: shift and filter, flags, 28 samples of four
//!    bits. A voice reads one halfword, four samples, per output sample
//!    while fewer than 11 samples are ready (`single-source (Mednafen)`).
//!    Flag 4 copies the block address to the repeat address, unless
//!    software wrote that register since the key on (`consensus`). After a
//!    block with flag 1 the voice goes to the repeat address and its end
//!    bit is set. Without flag 2 the envelope is cut to zero too, except
//!    for a noise voice (`consensus`). The lowest address bit is ignored.
//! 5. **Decoding.** Four bits become the top of a 16-bit number, shifted
//!    right by the shift value. The filter adds the last two samples times
//!    `(0, 0)`, `(60, 0)`, `(115, -52)`, `(98, -55)` or `(122, -60)`, each
//!    product divided by 64. The sum is limited to 16 bits. Filters 5 to 15
//!    act as filter 0 (`consensus`). Shifts 13 to 15 act
//!    as 9 (`single-source (DuckStation)`, U-4531).
//! 6. **Pitch.** `0x1000` is one sample per output sample, and `0x3fff` the
//!    highest step (`consensus`; \[1] says `0x4000`). With modulation the
//!    step is the signed pitch times one plus the last output of the voice
//!    before, cut to 16 bits. The output value comes from four samples and
//!    a table of 512 weights. Each product keeps one bit more than the
//!    result, and the sum drops it (`single-source (DuckStation)`, which
//!    cites captures of the hardware).
//! 7. **Rates** have a shift and a step. The level changes by
//!    `(7 - step) << (11 - shift)`, or by the complement of that when it
//!    falls. From shift 11 on the change stays and comes less often: a
//!    counter grows by `0x8000 >> (shift - 11)`, at least by one, and a
//!    change is due when it reaches `0x8000`. All rate bits set mean no
//!    change at all. An exponential fall scales the change by the level. An
//!    exponential rise is linear and four times slower from level `0x6000`
//!    (`consensus`; \[1] says above it).
//! 8. **Volume registers** with bit 15 clear set the present volume to
//!    twice their value at the next sample. With bit 15 set the volume
//!    sweeps: 14 exponential, 13 falling, 12 negative phase, 6..0 rate. A
//!    falling sweep that is at zero, or on the other side of it, snaps to
//!    zero (`consensus`), except an exponential one with negative phase.
//! 9. **Envelope.** Attack rises to `0x7fff`, decay falls exponentially
//!    until the level is below `(n + 1) * 0x800`, sustain rises or falls
//!    until the key off, release falls to zero. With control bit 15 clear
//!    every voice is held at zero (`single-source (Mednafen)`). After power
//!    on a voice is in release until its first key on (`choice`; the
//!    references differ, and only a written level shows it).
//! 10. **Capture.** Every sample the chip writes the disc input, left and
//!     right, and voices 1 and 3 after their envelope to four rings of 1 KiB
//!     at the start of memory. They raise the interrupt only if memory size
//!     bits 3..2 are not zero.
//! 11. **Noise** is a 16-bit shift register. The new bit is the parity of
//!     bits 15, 12, 11 and 10, inverted. A period of `0x20000 >> shift`
//!     samples holds `4 + step` shifts. Their places inside the period are
//!     `single-source (DuckStation)` (U-4530).
//! 12. **Reverb.** One round every two samples, the left side in the first
//!     and the right side in the second. Input and output pass a 39-tap
//!     filter. A round has two reflections (from the same and from the
//!     other side), four echoes and two all-pass filters. The order of
//!     rounding and limiting is `single-source (Mednafen)`. A reflection
//!     volume of `-0x8000` changes the sign of the kept part. With control
//!     bit 7 clear nothing is written, but the unit still reads and sounds.
//! 13. **Reverb addresses** are relative to a present address that counts
//!     up. A sum past the end of memory has the start of the work area
//!     added once (`consensus`).
//! 14. **Mixer.** Mute silences the voices and their part of the reverb
//!     input, not the two digital inputs. Those reach the reverb unit only
//!     when they are on (`single-source (Mednafen)`). The sums into the
//!     reverb unit, before and after the main volume are limited to 16
//!     bits.
//!
//! # Known unknowns
//!
//! - U-4530: where the shifts of the noise generator fall.
//! - U-4531: sample blocks with a shift of 13 to 15.
//!
//! # References
//!
//! 1. psx-spx, "Sound Processing Unit (SPU)",
//!    <https://psx-spx.consoledev.net/soundprocessingunitspu/>. Community
//!    hardware specification. Confidence: high for registers, medium for
//!    the behaviour inside a sample.
//! 2. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/spu.c`.
//!    Read for behaviour.
//! 3. DuckStation:
//!    `ref: duckstation@c5a0ba997fe9c3f2e58bf057d2f027f81c1bac32:src/core/spu.cpp`.
//!    Read for behaviour. Its reverb follows \[2] and is not a second voice
//!    for note 12.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "samples and register fields are explicit fixed-width bit patterns"
)]
#![allow(clippy::doc_markdown, reason = "product and signal names in prose")]

mod envelope;
mod gauss;
mod reverb;
mod spu;
mod voice;

use top_state::{MemBlock, MemClass, MemId};

pub use envelope::{Envelope, Volume};
pub use reverb::Reverb;
pub use spu::{QUEUE, Spu, State};
pub use voice::Voice;

/// Bus address of the first register.
pub const BASE: u32 = 0x1f80_1c00;
/// System clocks of one output sample.
pub const SAMPLE_CLOCKS: u32 = 768;
/// Voices of the chip.
pub const VOICES: usize = 24;
/// Halfwords of sound memory.
pub const MEMORY: usize = 0x4_0000;

/// Sound memory. The machine owns it. The halfwords are stored low byte
/// first, as the processor's bus orders them.
pub struct SoundMemory(MemBlock);

impl SoundMemory {
    /// A memory of zeros. `id` names it in the saved state.
    #[must_use]
    pub fn new(id: MemId) -> Self {
        Self(MemBlock::new(id, MemClass::Volatile, MEMORY * 2))
    }

    /// The halfword at a halfword address.
    ///
    /// # Panics
    /// Panics if `at` is past the end.
    #[must_use]
    pub fn get(&self, at: usize) -> u16 {
        let bytes = self.0.bytes();
        u16::from_le_bytes([bytes[at * 2], bytes[at * 2 + 1]])
    }

    /// Replaces it.
    ///
    /// # Panics
    /// Panics if `at` is past the end.
    pub fn set(&mut self, at: usize, value: u16) {
        assert!(self.0.write(at * 2, &value.to_le_bytes()));
    }

    /// All of them in order.
    pub fn iter(&self) -> impl Iterator<Item = u16> + '_ {
        let pairs = self.0.bytes().chunks_exact(2);
        pairs.map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
    }

    /// The memory as the state codec sees it.
    #[must_use]
    pub const fn block(&self) -> &MemBlock {
        &self.0
    }

    pub const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.0
    }
}

/// The watched address (note 1).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Watch {
    address: u32,
    armed: bool,
    hit: bool,
}

impl Watch {
    /// An access to one halfword.
    const fn check(&mut self, address: u32) {
        if self.armed && self.address == address {
            self.hit = true;
        }
    }

    /// A read by a voice, which also counts for the start of its block.
    const fn voice(&mut self, address: u32) {
        self.check(address);
        self.check(address & !7);
    }
}

/// Limits a value to 16 bits.
pub(crate) fn saturate(value: i32) -> i16 {
    value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}
