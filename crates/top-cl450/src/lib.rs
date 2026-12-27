// SPDX-License-Identifier: MPL-2.0
//! C-Cube CL450 MPEG-1 video decoder, host interface (programs 2.00–2.FF).
//!
//! # Used in
//!
//! The 3DO FMV cartridge behind the Woody bridge \[1]. No machine connects
//! this chip yet. The version of the program in the cartridge is unknown.
//!
//! # Overview
//!
//! The chip has a nominal 40 MHz clock, an active-low interrupt, a DMA
//! request and a pixel bus \[2]. The modelling boundary is the documented
//! command interface \[3]. This slice starts after program loading and
//! covers command delivery, interrupt service, coded input, sequence
//! defaults, picture recovery and synchronized decoding. Other command effects
//! and pixel output remain to be implemented.
//!
//! # Register / port map
//!
//! Byte offsets in the register bank, 16-bit accesses \[2]. Only the listed
//! fields are modelled. The bridge's indirect addressing is separate.
//!
//! ```text
//! 56  HOST_newcmd   R/W  bit 0 set by host, cleared on acceptance
//! 80  CMEM_control       bit 5 swaps the two bytes of a coded word
//! 84  CMEM_dmactrl       FIFO space and DMA enable (logical signals only)
//! 88  HOST_raddr      W  select one of 16 words
//! 8C  HOST_rdata    R/W  selected word, advance on write
//! 90  HOST_control    W  bit 7 acknowledges the interrupt
//! ```
//!
//! # Behaviour and quirks
//!
//! Hardware claims are `official` for the standard program, via the survey
//! in \[2]. API limits below are project contracts.
//!
//! 1. The program clears the host's sentinel in word 15 when ready. The host
//!    writes a command starting at word 0, then raises bit 0 of `HOST_newcmd`.
//!    The program takes the words before clearing that bit. Polls do not
//!    advance the program or the word address \[2] claims 7, 10 and 13.
//! 2. Bit 15 of the command selects immediate service. Other commands wait
//!    in order. While playing, the queue advances at picture completion.
//!    Idle and pause allow service without a picture \[2] claim 13. The
//!    caller supplies these events and the storage limit. A model error
//!    leaves the transaction unconsumed and specifies no bus response.
//! 3. Enabled events accumulate by OR. The program publishes a batch in
//!    host memory and asserts the pin only with the previous status clear.
//!    The host reads that word, zeros it, then acknowledges on `HOST_control`
//!    \[2] claim 13. The caller identifies the status word and supplies
//!    already enabled events. Publication is a separate program event.
//! 4. A 16-word FIFO feeds a 47,104-byte coded buffer. A full buffer stops
//!    transfer from the FIFO. DMA still requests input while enabled and
//!    the FIFO has space \[2] claim 11. We count the unconsumed elementary
//!    stream bytes in `top-mpeg1` against that limit. The caller presents
//!    bytes in stream order before the optional swap and clocks each word.
//! 5. The 33-bit reference counter advances once per 444 chip clocks.
//!    More than 3000 counts early repeats the previous picture. More than
//!    3000 late skips only B pictures \[2] claim 12. Compare modulo the
//!    counter range for distances below half a period. The caller supplies
//!    the target, including any extrapolation from an earlier time stamp.
//! 6. A detected error abandons the current picture. A damaged B leaves
//!    both predictors usable. After a damaged I or P, decoding waits for
//!    another I. The nearest good reference stays on display \[2] claim
//!    14. For a B between two references the caller identifies the nearer
//!    one in presentation time. No display clock is inferred here.
//!    For I, P and B pictures eligible for decoding, we count a terminating
//!    sequence error code, a malformed header, a rejected slice or missing
//!    macroblocks as damage. Without a readable type the decoder reports
//!    an unsupported picture. This detection set is a project choice (U-3747).
//! 7. At an explicit decode event, data error, sequence end, successful
//!    picture decode and sequence header contribute bits 0, 5, 6 and 9
//!    respectively, subject to the supplied enables \[2] claim 13.
//!    Making a frame available does not clock the display or publish an
//!    interrupt. Waiting for more bytes alone does not establish underflow.
//! 8. After program load, Reset or a sequence end, the decoder waits for
//!    an I picture and assumes 352 × 240 at 30 pictures/s with the default
//!    quantizer matrices \[2] claim 10. Only a real sequence header raises
//!    bit 9. We install the initial format on the first decode event and
//!    restore it on consuming the end code, after any pending frame has
//!    been returned with its original dimensions. A rejected header is
//!    not a sequence boundary. The caller supplies the Reset execution
//!    event separately from command acceptance (U-3748).
//! 9. At a synchronized decode event, compare the target for the buffered
//!    picture before decoding its slices (note 5, \[2] claim 12). An early
//!    picture stays in the coded buffer. Keep showing the previous picture
//!    and retry the same target one picture time later. A late B leaves
//!    the buffer without replacing the shown picture or either predictor.
//!    Neither case completes a decode or raises bit 6 (\[2] claim 13).
//!    The caller advances guest time and looks up targets by the picture
//!    start offset \[4]. The decoder checks the header, predictors and
//!    terminating error code before comparison. This order, including
//!    passing over slice errors in skipped pictures, is a model choice
//!    pending evidence on error priority (U-3749).
//!
//! # Known unknowns
//!
//! - U-3740 — mapping of the bridge's address port.
//! - U-3741 — cartridge program version and deviations from the standard.
//! - U-3743 — bridge DMA thresholds and control signals.
//! - U-3745 — clock source and picture decoding cost.
//! - U-3747 — which bitstream errors the program detects.
//! - U-3748 — command service times, queue depth and status location.
//! - U-3749 — timing comparison versus error detection on damaged pictures.
//!
//! # References
//!
//! - \[1] 3DO survey, `crates/top-machine-tdo/src/pbus.rs:802-829`.
//! - \[2] `docs/specs/tdo/fmv-cartridge.md:115-190,235-245`, §§6–7, citing
//!   C-Cube, *CL450 MPEG Video Decoder User's Manual*, 90-1450-101 (1994),
//!   §§4.1, 8.3.1, 8.3.3, 10.1–2, 11.4, 12.2–3, 13.2.3, 13.3.1 and 15.2,
//!   tables 8-3, 8-4, 9-2 and 11-2. <https://bitsavers.org/components/c-cube/>
//! - \[3] U-3741 decision, <https://github.com/Tower-of-Power/topemu/issues/903#issuecomment-8010484877>.
//! - \[4] Elementary stream offsets, `crates/top-mpeg1/src/lib.rs:121-123`,
//!   citing ISO/IEC 11172-1:1993 §2.4.3. Target lookup is a caller contract.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod clock;
mod host;
mod input;

pub use clock::{Decision, ReferenceClock};
pub use host::{Acceptance, Command, Host, HostError, Opcode, Service, reset_sequence};
pub use input::{CODED_CAPACITY, CodedInput};

#[cfg(test)]
mod tests;
