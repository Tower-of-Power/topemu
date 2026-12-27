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
//! covers command delivery, interrupt masking and service, coded input, sequence
//! defaults, picture recovery and synchronized decoding from packet time
//! stamps, including the `NewPacket` format used by Portfolio. The display
//! event hands off a frame in presentation order. Other command effects
//! and the pixel bus remain to be implemented.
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
//! 90  HOST_control  R/W  bit 7 reads low on interrupt, write 1 to release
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
//!    The standard sequence clears the word before releasing the pin
//!    \[2] claim 13. Portfolio reverses those writes (note 16). The caller
//!    supplies the status word and initial mask. Publication is separate.
//! 4. A 16-word FIFO feeds a 47,104-byte coded buffer. A full buffer stops
//!    transfer from the FIFO. DMA still requests input while enabled and
//!    the FIFO has space \[2] claim 11. We count the unconsumed elementary
//!    stream bytes in `top-mpeg1` against that limit. The caller presents
//!    bytes in stream order before the optional swap and clocks each word.
//! 5. The 33-bit reference counter advances once per 444 chip clocks.
//!    More than 3000 counts early repeats the previous picture. More than
//!    3000 late skips only B pictures \[2] claim 12. Compare modulo the
//!    counter range for distances below half a period. The caller can supply
//!    individual targets or describe packets (note 10).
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
//!    respectively, subject to the active mask \[2] claim 13.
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
//!    The caller advances guest time. Target lookup uses the picture
//!    start offset \[4]. The decoder checks the header, predictors and
//!    terminating error code before comparison. This order, including
//!    passing over slice errors in skipped pictures, is a model choice
//!    pending evidence on error priority (U-3749).
//! 10. A packet stamp belongs to the first picture starting in its payload
//!     \[4]. Count only elementary video bytes, using the first byte of
//!     the start code even if the code crosses a packet boundary. Before
//!     the first stamp, decode freely. For a missing stamp, add a picture
//!     period to the preceding target \[2] claim 12. Supply lengths and
//!     targets directly or dispatch the commands described in note 13.
//! 11. Model choices (U-3750). Advance once per consumed picture in coded
//!     order, including a late B or a rejected picture. A retry consumes
//!     neither a stamp nor a period. Use the preceding picture's rate
//!     \[5] and the MPEG time base of 90,000 ticks/s \[4]. Carry fractions
//!     in quarter ticks, dropping them only for comparison. An explicit
//!     stamp replaces the prediction. A sequence end or an unknown rate
//!     stops extrapolation without discarding stamps for later pictures.
//! 12. `SetInterruptMask` (0104) is queued. The defined sources occupy
//!     bits 0–6 and 8–11 \[2] claim 13. In this model (U-3751), dispatch
//!     replaces the enables with the set bits in argument word 1 of the
//!     accepted command. Sample the mask when an event occurs. Thus a
//!     picture that permits dispatch uses the old mask. A mask change
//!     leaves accumulated events, published status and the pin alone.
//! 13. Portfolio sends `NewPacket` (0408) before video DMA and waits for
//!     acceptance. Word 1 counts elementary bytes before DMA alignment.
//!     Word 2 bit 15 marks a valid presentation time stamp (PTS). Bits 1:0
//!     of that word carry PTS bits 31:30. Words 3 and 4 carry bits 29:15
//!     and 14:0 in their low 15 bits. Unstamped packets still supply a
//!     length. Confidence: `official (vendor source)` for the host writes
//!     \[6]. The driver supplies no separate decode time stamp.
//! 14. Model choices (U-3750). At queued dispatch, read only those fields
//!     from the accepted snapshot. The caller maps a valid 32-bit PTS to
//!     a 33-bit decode target once per nonempty packet. A lack of stamp
//!     storage leaves the command queued and the timeline unchanged.
//!     Dispatch before decoding the packet's bytes. Acceptance alone
//!     neither advances the timeline nor schedules a decode.
//! 15. Showing a new picture contributes bit 1, distinct from decoding
//!     one (bit 6) \[2] claim 13, \[7]. At a caller-scheduled display event,
//!     take the frame in display order \[8] once and sample the current
//!     mask. A decoded reference may release the previous reference. A B
//!     picture releases itself. A flush supplies the last reference.
//!     Repeats and error holds supply no new picture. This whole-frame
//!     interface lasts until the next decode step. It cannot yet model
//!     starting B output during slice decoding \[2] §7 (U-3753).
//! 16. Portfolio reads host word 10, reads `HOST_control` and writes it
//!     back with bit 7 set to release the pin. It clears the status word
//!     separately, delaying that write on underflow. Confidence:
//!     `official (vendor source)` for the register fields and accesses
//!     \[7]. In either order both the pin and word must be clear before
//!     the next publication. Neither write discards accumulated events.
//!
//! # Known unknowns
//!
//! - U-3740 — mapping of the bridge's address port.
//! - U-3741 — cartridge program version and deviations from the standard.
//! - U-3743 — bridge DMA thresholds and control signals.
//! - U-3745 — clock source and picture decoding cost.
//! - U-3747 — which bitstream errors the program detects.
//! - U-3748 — command service times, queue depth and other program layouts.
//! - U-3749 — timing comparison versus error detection on damaged pictures.
//! - U-3750 — PTS conversion, packet service and extrapolation.
//! - U-3751 — initial interrupt mask, polarity and order of mask changes.
//! - U-3753 — display interrupt phase, repeats and held references.
//!
//! # References
//!
//! - \[1] 3DO survey, `crates/top-machine-tdo/src/pbus.rs:802-829`.
//! - \[2] `docs/specs/tdo/fmv-cartridge.md:114-189,253-260`, §§6–7, citing
//!   C-Cube, *CL450 MPEG Video Decoder User's Manual*, 90-1450-101 (1994),
//!   §§4.1, 8.3.1, 8.3.3, 10.1–2, 11.4, 12.2–3, 13.2.3, 13.3.1 and 15.2,
//!   tables 8-3, 8-4, 9-2 and 11-2. <https://bitsavers.org/components/c-cube/>
//! - \[3] U-3741 decision, <https://github.com/Tower-of-Power/topemu/issues/903#issuecomment-8010484877>.
//! - \[4] Packet association and time base, `crates/top-mpeg1/src/lib.rs:121-123`
//!   and `crates/top-mpeg1/src/system.rs:44-56`, ISO/IEC 11172-1:1993 §2.4.3.
//! - \[5] Picture rates, `crates/top-mpeg1/src/video.rs:139-154`,
//!   ISO/IEC 11172-2:1993 §2.4.3.2. Both ISO citations follow the decoder
//!   spec (single source, section numbers unverified).
//! - \[6] The 3DO Company, Portfolio OS, `trapexit/portfolio_os` at
//!   `bee7b0c8e4287083c73cb5497b658880c9e7af8e`, under `src/drivers/fmv/`:
//!   `FMVVideoDriver.c:405-417,458-504` (payload and DMA), `CL450.h:172`
//!   (opcode), `CL450.c:118-158,799-844` (host words and handshake).
//! - \[7] Same revision, `FMVVideoDriverImp.h:28-40` (event bits),
//!   `FMVVideoDriver.c:352-375,506-511,549-621` (DMA and interrupt service),
//!   `CL450.h:82-86,111-115` (fields), `CL450.c:911-934,971-975` (accesses).
//! - \[8] Decoder contract, `crates/top-mpeg1/src/video.rs:292-309,429-432`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod clock;
mod host;
mod input;
mod packet;

pub use clock::{Decision, ReferenceClock};
pub use host::{Acceptance, Command, Host, HostError, Opcode, Service, reset_sequence};
pub use input::{CODED_CAPACITY, CodedInput};
pub use packet::PacketTiming;

#[cfg(test)]
mod tests;
