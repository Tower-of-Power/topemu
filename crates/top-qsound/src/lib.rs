// SPDX-License-Identifier: MPL-2.0
//! # Capcom DL-1425 `QSound` external logic
//!
//! ## Overview and port map
//!
//! The CPU, internal program, ROM mapping and analogue path belong to the
//! board. Connect the DSP16A's active parallel strobes, external program
//! reads and serial outputs here. Both CP System Dash and CPS-2 use the
//! same byte-wide Z80 ports \[1–3]. Confidence is single-source except for
//! the measured 60 MHz input on the CPS-2 93646A-6 \[2].
//!
//! ```text
//! D000 W   stage bits 15:8        D001 W   stage bits 7:0
//! D002 W   submit destination     D007 R   ready in bit 7
//! PDX0 R   address then data      PDX0/1 W sample offset and bank bit 15
//! EXM read bank in A14:0          D15:8    sample byte, D7:0 grounded
//! OCK ↑    sample OLD, OSE, DO    PSEL     0 left, 1 right
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **One request.** Submission captures both bytes and raises INT.
//!    Reset releases INT and reports ready. A second submit while busy
//!    replaces the unaccepted request (provisional). The first input strobe
//!    consumes the address, releases INT and schedules ready at the board's
//!    next synchronization boundary. Hold the accepted word through its
//!    data strobe even if another command arrives. The DSP sees a one-read
//!    delay in its own PDX latch. It takes three reads to collect a pair.
//! 2. **Samples.** The current external address supplies the *next* low
//!    15 bank bits. A parallel write sets the full offset and high bank bit
//!    immediately. The first read primes the bank. Follow the zero-fill
//!    connection in \[1] over its earlier duplication hypothesis.
//! 3. **Stereo.** On rising OCK detect falling OLD. At the following rising
//!    edge, OSE low qualifies bit 15 and PSEL selects the channel for all
//!    16 bits. Ignore empty frames. Emit a signed pair once both channels
//!    have arrived. Capture before gain. The program supplies the cadence:
//!    5 MHz OCK and normally 1248 machine cycles per pair (312500/13 Hz).
//!    No timers synthesize samples or command completions here.
//! 4. **Reset.** Abandon partial transfers and clear latches and output,
//!    including the provisional bank and word-select phase.
//!
//! ## Known unknowns
//!
//! U-5660 covers reset retention, busy writes, PSEL on input, bank wiring
//! and ready delay. U-5661 covers channel identification and cabinet gain.
//! U-5620 covers independent timing verification on Dash. Use the same
//! input latch for both PSEL values as in \[1].
//!
//! ## References
//!
//! MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab, single-source:
//! - \[1] src/devices/sound/qsound.cpp:10–65,147–178,196–213,247–253,278–395.
//! - \[2] src/mame/capcom/cps2.cpp:110–145,1809–1855.
//! - \[3] src/mame/capcom/cps1.cpp:664–697,4018–4045.
//! - Board synthesis at `TopEmu` 5d041a182, docs/research/cps2/README.md:363–390
//!   and docs/research/cps1/README.md:424–459.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, StateError, Stateful, pod_struct};

#[cfg(test)]
mod tests;

/// Board-side host ports relative to D000.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Port {
    High,
    Low,
    Address,
}

/// All latches between the sound CPU, DSP and DAC.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QSound {
    stage: [u8; 2],
    request: Option<u8>,
    submitted: u16,
    accepted: Option<u16>,
    ready: bool,
    bank: u16,
    offset: u16,
    old_high: bool,
    armed: bool,
    channel: u8,
    bits: u8,
    shift: u16,
    fresh: u8,
    samples: [i16; 2],
}

pod_struct!(QSound {
    1 => stage: [u8; 2],
    2 => request: Option<u8>,
    3 => submitted: u16,
    4 => accepted: Option<u16>,
    5 => ready: bool,
    6 => bank: u16,
    7 => offset: u16,
    8 => old_high: bool,
    9 => armed: bool,
    10 => channel: u8 => 0..2,
    11 => bits: u8 => 0..16,
    12 => shift: u16,
    13 => fresh: u8 => 0..3,
    14 => samples: [i16; 2],
});

impl Default for QSound {
    fn default() -> Self {
        Self::new()
    }
}

impl QSound {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stage: [0; 2],
            request: None,
            submitted: 0,
            accepted: None,
            ready: true,
            bank: 0,
            offset: 0,
            old_high: true,
            armed: false,
            channel: 0,
            bits: 0,
            shift: 0,
            fresh: 0,
            samples: [0; 2],
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn write(&mut self, port: Port, byte: u8) {
        match port {
            Port::High => self.stage[0] = byte,
            Port::Low => self.stage[1] = byte,
            Port::Address => {
                self.submitted = u16::from_be_bytes(self.stage);
                self.request = Some(byte);
                self.ready = false;
            }
        }
    }

    #[must_use]
    pub const fn status(&self) -> u8 {
        if self.ready { 0x80 } else { 0 }
    }

    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.request.is_some()
    }

    /// Publish the ready transition after the DSP cycle, before host writes.
    pub fn synchronize(&mut self) {
        self.ready = !self.interrupt();
    }

    /// PIDS release. The DSP owns the input latch and strobe duration.
    pub fn parallel_read(&mut self) -> u16 {
        if let Some(word) = self.accepted.take() {
            return word;
        }
        if let Some(address) = self.request.take() {
            self.accepted = Some(self.submitted);
            return u16::from(address);
        }
        self.submitted
    }

    /// PODS release. Both logical ports share the offset latch.
    pub fn parallel_write(&mut self, psel: bool, offset: u16) {
        self.bank = (self.bank & 0x7fff) | (u16::from(psel) << 15);
        self.offset = offset;
    }

    /// Physical byte address on the next sample transaction, before board masking.
    #[must_use]
    pub fn sample_address(&self) -> u32 {
        (u32::from(self.bank) << 16) | u32::from(self.offset)
    }

    /// External program read. The board resolves unpopulated banks and mirrors.
    pub fn sample_read(&mut self, address: u16, read: impl FnOnce(u32) -> u8) -> u16 {
        let byte = read(self.sample_address());
        self.bank = (self.bank & 0x8000) | (address & 0x7fff);
        u16::from(byte) << 8
    }

    /// Sample pins just before the DSP changes DO on rising OCK.
    /// Pass None for an empty shift register (OSE high).
    pub fn serial_rising(
        &mut self,
        old_high: bool,
        data: Option<bool>,
        psel: bool,
    ) -> Option<[i16; 2]> {
        let start = self.armed;
        self.armed = self.old_high && !old_high;
        self.old_high = old_high;
        let Some(bit) = data else {
            self.bits = 0;
            self.shift = 0;
            return None;
        };
        if self.bits == 0 {
            if !start {
                return None;
            }
            self.channel = u8::from(psel);
        }
        self.shift = (self.shift << 1) | u16::from(bit);
        self.bits += 1;
        if self.bits != 16 {
            return None;
        }
        self.samples[usize::from(self.channel)] = i16::from_ne_bytes(self.shift.to_ne_bytes());
        self.shift = 0;
        self.bits = 0;
        self.fresh |= 1 << self.channel;
        if self.fresh == 3 {
            self.fresh = 0;
            Some(self.samples)
        } else {
            None
        }
    }

    /// Current DAC holds in left, right order.
    #[must_use]
    pub const fn samples(&self) -> [i16; 2] {
        self.samples
    }
}

impl Stateful for QSound {
    type Scalars = Self;
    type Config = ();
    const CHUNK: [u8; 4] = *b"QSND";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }
    fn load_scalars(&mut self, state: &Self) {
        *self = *state;
    }

    fn validate(state: &Self, (): &()) -> Result<(), StateError> {
        if (state.ready && state.interrupt())
            || (state.armed && state.old_high)
            || state.channel > 1
            || state.fresh > 2
            || state.bits >= 16
            || state.shift >> state.bits != 0
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
