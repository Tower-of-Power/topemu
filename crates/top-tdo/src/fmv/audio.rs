// SPDX-License-Identifier: MPL-2.0
//! Standalone Woody audio DMA FIFOs, `top-mpeg1-audio` handoff, PCM ring,
//! audio status/interrupt flags and reset path.
//!
//! # Overview
//!
//! Woody bridges MADAM's two external audio DMA channels to the cartridge's
//! MPEG-1 Layer I/II audio decoder (`RAMtoEXTERNAL` for coded bitstream input
//! and `EXTERNALtoRAM` for decoded 16-bit stereo PCM output) through a pair
//! of 16-byte bridge FIFOs \[1, 2, 3]. This standalone module connects those
//! FIFOs and DMA transfer boundaries directly to [`top_mpeg1_audio::Audio`],
//! buffering decoded stereo samples in a fixed-size PCM output ring and
//! reporting DMA completion and decoder status interrupts to callers without
//! installing a cartridge on the console bus.
//!
//! # Register / port map
//!
//! Woody `FMVCNTL` (`0x0340_C010`/`0x0340_C014`) audio bits, MADAM audio DMA
//! groups and CLIO `INT1` lines \[2, 3, 5, 7, 10, 11]:
//!
//! ```text
//! FMVCNTL bit 24  W/R  skip first audio halfword on RAMtoEXTERNAL
//! FMVCNTL bit 23  W/R  skip last audio halfword on RAMtoEXTERNAL
//! FMVCNTL bit 20  W/R  SBOF (set after reset, cleared by Portfolio at init; U-3743)
//! FMVCNTL bit 17  W/R  GPIO0 (pulsed high then low with bit 14 to clear audio IRQ)
//! FMVCNTL bit 14  W/R  GPIODIR0 (enables GPIO0 output for audio IRQ clear)
//! FMVCNTL bit 5   W/R  enable audio DMA in (RAMtoEXTERNAL)
//! FMVCNTL bit 4   W/R  enable audio DMA out (EXTERNALtoRAM)
//! FMVCNTL bit 2   W1   reset audio decoder (write-1 strobe, reads 0)
//! FMVCNTL bit 1   W1   reset FMV subsystem (write-1 strobe, reads 0)
//! 0330_04E0       DMA  RAMtoEXTERNAL: aligned source, byte length minus four
//! 0330_0560       DMA  EXTERNALtoRAM: aligned destination, byte length minus four
//! CLIO INT1 bit 2      PDINT: level-sensitive shared peripheral interrupt
//! CLIO INT1 bit 6      DEXTW: edge-triggered RAMtoEXTERNAL completion
//! CLIO INT1 bit 7      DEXTR: edge-triggered EXTERNALtoRAM completion
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Coded input DMA alignment (`RAMtoEXTERNAL`).** For halfword-aligned
//!    coded audio writes, Portfolio rounds the source address down to a
//!    four-byte boundary (adding 2 to the length and setting `FMVCNTL` bit
//!    24), rounds an odd-halfword length up to a four-byte boundary (adding 2
//!    and setting bit 23), programs MADAM with `aligned_length - 4`, and
//!    enables `FMVCNTL` bit 5 last \[2, 10]. Zero-length writes start no
//!    transfer and instead act as end-of-stream / reset signals \[10].
//!    Woody's audio write FIFO holds 16 bytes (8 halfwords), and Portfolio's
//!    overview notes that write DMA bursts (4 × 4 bytes) fire when the input
//!    FIFO is empty \[2, 10]. Confidence: `official (vendor source)` for the
//!    programming sequence, FIFO size and burst note. Model contract
//!    (U-3754, matching U-3752): Portfolio sets bits 24 and 23 without
//!    explicitly clearing them between writes, whereas the standalone bridge
//!    leaves `FMVCNTL` unchanged and expects the caller to supply the
//!    effective bits once `ADMA_IN` is enabled; each RAM word is accepted
//!    individually when space exists for every retained halfword, and a new
//!    input transfer may start once all RAM words have been queued even while
//!    buffered halfwords drain into the decoder.
//! 2. **Coded handoff to `top-mpeg1-audio`.** Each transfer event moves one
//!    halfword (2 bytes) in ascending RAM address order from Woody's 16-byte
//!    write FIFO into [`top_mpeg1_audio::Audio`]'s 4,096-byte coded buffer.
//!    Model contract (U-3754): if fewer than 2 bytes are free in the coded
//!    buffer, the transfer stalls without consuming a partial halfword.
//!    `top-mpeg1-audio` locks onto a Layer I or II stream once two matching
//!    headers appear consecutively and emits 384 (Layer I) or 1,152 (Layer
//!    II) stereo sample pairs per frame.
//! 3. **PCM output ring and read FIFO (`EXTERNALtoRAM`).** Portfolio
//!    configures the audio decoder for 16-bit MSB-first stereo PCM and
//!    accounts 1,152 stereo pairs × 4 bytes = 4,608 bytes per Layer II access
//!    unit \[10, 11]. Woody's audio read FIFO holds 16 bytes (4 stereo
//!    32-bit words), and Portfolio's overview notes that read DMA bursts
//!    (4 × 4 bytes) fire when the output FIFO is full \[2, 10]. Portfolio
//!    programs MADAM before enabling `FMVCNTL` bit 4, leaves bit 4 enabled
//!    between consecutive reads so the bridge buffers decoded PCM, and
//!    temporarily clears bit 4 to pause an in-progress read when no write
//!    request is pending \[10]. Confidence: `official (vendor source)` for
//!    the driver sequence, 16-bit MSB-first setup, 16-byte read FIFO and
//!    burst note. Model contract (U-3744, U-3754): decoded frames land in a
//!    2,304-sample-pair (`2 * MAX_SAMPLES`) PCM ring;
//!    [`AudioPath::step_decode`] stalls with [`AudioDecodeStep::OutputStalled`]
//!    whenever fewer than `MAX_SAMPLES` pairs are free; each read-FIFO
//!    transfer packs one stereo pair into a big-endian 32-bit word
//!    `[left_hi, left_lo, right_hi, right_lo]` and callers pop single words
//!    rather than mandatory 4-word bursts.
//! 4. **DMA completion and peripheral interrupts.** MADAM signals
//!    `RAMtoEXTERNAL` completion on CLIO `INT1` bit 6 (`DEXTW`) and
//!    `EXTERNALtoRAM` completion on CLIO `INT1` bit 7 (`DEXTR`) \[3, 5, 7,
//!    10]. Audio decoder events (such as sampling-rate change and PCM output
//!    underflow) share the level-sensitive peripheral interrupt line
//!    (`UNCINT-` -> CLIO `INT1` bit 2 `PDINT`), and Portfolio clears Woody's
//!    audio interrupt latch by enabling `GPIODIR0` (bit 14) and pulsing
//!    `GPIO0` (bit 17) high then low \[10, 11]. Confidence: `official` for
//!    the CLIO `INT1` lines, `official (vendor source)` for the `GPIO0`
//!    clear sequence. Model contract (U-3744, U-3754): [`AudioStatus`]
//!    exposes decoder and DMA completion flags; enabled decoder events latch
//!    [`AudioPath::interrupt_asserted`] until released explicitly or through
//!    [`super::Woody::acknowledge_audio_interrupt`]. On hardware,
//!    `INT_OUT_UFLOW` is raised by the audio decoder while an empty Woody
//!    read FIFO simply withholds `EXTREQR`; as a standalone model mapping,
//!    calling [`AudioPath::pop_pcm_word`] with an empty read FIFO while an
//!    output transfer is active raises [`AudioStatus::OUTPUT_UNDERFLOW`]
//!    without advancing the DMA count (callers that poll without signalling
//!    underflow should check [`AudioPath::read_fifo_bytes`] first).
//! 5. **Reset and transfer abort behaviour.** Portfolio writes `1` to
//!    `FMVCNTL_S` bit 2 (`RESETAUDIO`) without clearing it during hard audio
//!    reset (and likewise sets `RESETVIDEO` without clearing it), issues a
//!    chip-side reset write on end-of-stream or output underflow, and leaves
//!    `FMVCNTL` bit 1 (`RESETFMV`) unused due to a silicon clock-sync bug
//!    \[2, 8, 10, 11]. Confidence: `official (vendor source)` for the driver
//!    writes. Model contract (U-3743, U-3754): [`super::Woody`] treats writes
//!    to `FMVCNTL_S` bits 2 and 1 as self-clearing write-1 strobes that block
//!    audio DMA until [`super::Woody::sync_audio_reset`] applies
//!    [`AudioPath::reset`] (full reset of FIFOs, active DMA state,
//!    `top-mpeg1-audio`, PCM ring, status flags and interrupt enables);
//!    [`AudioPath::reset_decoder`] flushes the decoder, PCM ring and read
//!    FIFO while preserving interrupt enables and active DMA descriptors;
//!    [`AudioPath::abort_input`] and [`AudioPath::abort_output`] cancel an
//!    active transfer mid-stream without resetting the decoder.
//!
//! # Known unknowns
//!
//! - U-1037 — channel-specific MADAM length masks and completion.
//! - U-3743 — DMA request thresholds, `SBOF` gating and `FMVCNTL` reset polarity.
//! - U-3744 — TMS320AV110 and L64111 register maps (`AUDREG`) and PCM packing.
//! - U-3754 — audio skip latch timing, FIFO burst/stall rules, underflow
//!   mapping, PCM buffer depth, reset strobe readback and `GPIO0` clear edge.
//!
//! # References
//!
//! - \[2] The 3DO Company, Portfolio OS, `trapexit/portfolio_os` at
//!   `bee7b0c8e4287083c73cb5497b658880c9e7af8e`, under `src/drivers/fmv/`:
//!   `Woody.h:122-146,183-184`, `Woody.c:12-19,99-117,198-214`.
//! - \[3] `crates/top-machine-tdo/src/pbus.rs:280-307` (register and DMA map).
//! - \[5] `crates/top-madam/src/lib.rs:211-223,803-819` (DMA stack and length sign).
//! - \[7] `crates/top-clio/src/lib.rs:257-270` (`INT1` bits 2, 6 and 7).
//! - \[8] Same revision as \[2], `Woody.c:283` (set-only `RESETVIDEO` write).
//! - \[10] Same revision as \[2], `FMVAudioDriver.c:167-177,287-288,636-659,677-680,793-910,933-1094,1182-1184`
//!   (FIFO burst overview, PCM size, DMA setup, alignment, pausing, completion and interrupts).
//! - \[11] Same revision as \[2], `AV110.c:121-127,220-261,374-379,419-433`
//!   (set-only `RESETAUDIO` write, 16-bit MSB-first PCM setup and `GPIO0` clear).

use core::fmt;

use top_mpeg1_audio::{Audio, CODED_BYTES, FrameInfo, Header, MAX_SAMPLES, Samples, Step};

/// CLIO `INT1` bit 6 (`DEXTW`): edge-triggered `RAMtoEXTERNAL` DMA completion (note 4).
pub const AUDIO_DMA_IN_INT1_BIT: u32 = 1 << 6;
/// CLIO `INT1` bit 7 (`DEXTR`): edge-triggered `EXTERNALtoRAM` DMA completion (note 4).
pub const AUDIO_DMA_OUT_INT1_BIT: u32 = 1 << 7;
/// Woody coded audio write FIFO size in bytes (8 halfwords, note 1).
pub const AUDIO_WRITE_FIFO_BYTES: usize = 16;
/// Woody decoded PCM read FIFO size in bytes (4 stereo 32-bit words, note 3).
pub const AUDIO_READ_FIFO_BYTES: usize = 16;
/// Capacity of the standalone decoded PCM output ring in stereo sample pairs (note 3).
pub const PCM_RING_SAMPLES: usize = MAX_SAMPLES * 2;

const WRITE_HALFWORDS: usize = AUDIO_WRITE_FIFO_BYTES / 2;
const READ_WORDS: usize = AUDIO_READ_FIFO_BYTES / 4;
const AUDIO_DMA_IN_ENABLE: u32 = 1 << 5;
const AUDIO_DMA_OUT_ENABLE: u32 = 1 << 4;
const AUDIO_SKIP_FIRST: u32 = 1 << 24;
const AUDIO_SKIP_LAST: u32 = 1 << 23;
const INVALID_LENGTH_BITS: u32 = (1 << 31) | 3;

/// Status and interrupt event flags reported by [`AudioPath`] (note 4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioStatus(u32);

impl AudioStatus {
    /// No events pending.
    pub const EMPTY: Self = Self(0);
    /// A Layer I or Layer II frame decoded into the PCM output ring.
    pub const FRAME_DECODED: Self = Self(1 << 0);
    /// The decoded frame's sampling frequency changed from the preceding frame.
    pub const SAMPLE_RATE_CHANGED: Self = Self(1 << 1);
    /// An active `EXTERNALtoRAM` pop found Woody's audio read FIFO empty.
    pub const OUTPUT_UNDERFLOW: Self = Self(1 << 2);
    /// A damaged frame was replaced with silence or non-frame bytes were skipped.
    pub const STREAM_DAMAGED: Self = Self(1 << 3);
    /// The `RAMtoEXTERNAL` DMA transfer accepted its final RAM word.
    pub const INPUT_DMA_COMPLETE: Self = Self(1 << 4);
    /// The `EXTERNALtoRAM` DMA transfer emitted its final PCM word.
    pub const OUTPUT_DMA_COMPLETE: Self = Self(1 << 5);
    /// Decoder events eligible to drive Woody's peripheral audio interrupt latch.
    pub const DECODER_EVENTS: Self = Self(0x0f);
    /// All defined status flags.
    pub const ALL: Self = Self(0x3f);

    /// Raw bitmask representation.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Construct a flag set, discarding undefined bits.
    #[must_use]
    pub const fn from_bits_truncate(bits: u32) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// True when no flags are set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// True when all flags in `other` are set in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Bitwise union of two flag sets.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Flags in `self` that are not set in `other`.
    #[must_use]
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Bitwise intersection of two flag sets.
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

/// Outcome of one caller-scheduled [`AudioPath::step_decode`] call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioDecodeStep {
    /// No complete frame is buffered in `top-mpeg1-audio`; feed more coded audio bytes.
    NeedInput,
    /// The PCM output ring lacks room for `MAX_SAMPLES` pairs; drain decoded PCM first.
    OutputStalled,
    /// One MPEG-1 Layer I or II frame was decoded and queued into the PCM output ring.
    Frame(FrameInfo),
    /// Non-frame bytes were skipped while searching for MPEG-1 audio sync.
    Skipped { stream_offset: u64, bytes: usize },
}

/// Standalone Woody FMV audio DMA FIFOs, `top-mpeg1-audio` decoder, PCM output
/// ring and interrupt/status state.
#[derive(Clone)]
pub struct AudioPath {
    write_fifo: [[u8; 2]; WRITE_HALFWORDS],
    write_head: usize,
    write_used: usize,
    input_remaining: u32,
    skip_first: bool,
    skip_last: bool,

    decoder: Audio,
    last_header: Option<Header>,

    pcm_ring: [[i16; 2]; PCM_RING_SAMPLES],
    pcm_head: usize,
    pcm_used: usize,

    read_fifo: [[u8; 4]; READ_WORDS],
    read_head: usize,
    read_used: usize,
    output_remaining: u32,

    status: AudioStatus,
    irq_enable: AudioStatus,
    irq_pending: bool,
    dma_irq_pending: u32,
}

impl Default for AudioPath {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for AudioPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioPath")
            .field("write_fifo_bytes", &self.write_fifo_bytes())
            .field("input_remaining", &self.input_remaining)
            .field("decoder_buffered_bytes", &self.decoder_buffered_bytes())
            .field("last_header", &self.last_header)
            .field("pcm_ring_samples", &self.pcm_used)
            .field("read_fifo_bytes", &self.read_fifo_bytes())
            .field("output_remaining", &self.output_remaining)
            .field("status", &self.status)
            .field("irq_enable", &self.irq_enable)
            .field("irq_pending", &self.irq_pending)
            .field("dma_irq_pending", &self.dma_irq_pending)
            .finish_non_exhaustive()
    }
}

impl AudioPath {
    /// Construct a cold audio path with empty FIFOs, silent decoder and no
    /// pending interrupts.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            write_fifo: [[0; 2]; WRITE_HALFWORDS],
            write_head: 0,
            write_used: 0,
            input_remaining: 0,
            skip_first: false,
            skip_last: false,
            decoder: Audio::COLD,
            last_header: None,
            pcm_ring: [[0; 2]; PCM_RING_SAMPLES],
            pcm_head: 0,
            pcm_used: 0,
            read_fifo: [[0; 4]; READ_WORDS],
            read_head: 0,
            read_used: 0,
            output_remaining: 0,
            status: AudioStatus::EMPTY,
            irq_enable: AudioStatus::EMPTY,
            irq_pending: false,
            dma_irq_pending: 0,
        }
    }

    /// Full hard reset of the Woody audio FIFOs, active DMA transfers,
    /// `top-mpeg1-audio` decoder, PCM ring, status flags and interrupt state
    /// (note 5).
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Soft decoder reset matching Portfolio's end-of-stream / underflow chip
    /// reset: resets `top-mpeg1-audio` to cold state and flushes the PCM ring
    /// and audio read FIFO while preserving interrupt enables and in-progress
    /// DMA descriptors (note 5, U-3754).
    pub fn reset_decoder(&mut self) {
        self.decoder = Audio::COLD;
        self.last_header = None;
        self.pcm_ring = [[0; 2]; PCM_RING_SAMPLES];
        self.pcm_head = 0;
        self.pcm_used = 0;
        self.read_fifo = [[0; 4]; READ_WORDS];
        self.read_head = 0;
        self.read_used = 0;
    }

    /// Begin a `RAMtoEXTERNAL` coded audio write using the effective `FMVCNTL`
    /// word and sign-extended MADAM length register (`aligned_bytes - 4`,
    /// note 1). Returns the payload byte count after stripping selected outer
    /// halfwords. Busy, disabled, unaligned, exhausted or empty transfers
    /// return `None` without mutating state.
    #[must_use]
    pub fn start_input(&mut self, control: u32, dma_length: u32) -> Option<u32> {
        if self.input_active()
            || control & AUDIO_DMA_IN_ENABLE == 0
            || dma_length & INVALID_LENGTH_BITS != 0
        {
            return None;
        }
        let total = dma_length + 4;
        let padding = (control & (AUDIO_SKIP_FIRST | AUDIO_SKIP_LAST)).count_ones() * 2;
        if total == padding {
            return None;
        }
        self.input_remaining = total;
        self.skip_first = control & AUDIO_SKIP_FIRST != 0;
        self.skip_last = control & AUDIO_SKIP_LAST != 0;
        Some(total - padding)
    }

    /// Cancel an active `RAMtoEXTERNAL` coded input transfer mid-stream
    /// without flushing already-queued FIFO bytes or resetting the decoder
    /// (note 5). Does not raise [`AudioStatus::INPUT_DMA_COMPLETE`].
    pub fn abort_input(&mut self) {
        self.input_remaining = 0;
        self.skip_first = false;
        self.skip_last = false;
    }

    /// True until the final RAM word of the active `RAMtoEXTERNAL` transfer is
    /// accepted.
    #[must_use]
    pub const fn input_active(&self) -> bool {
        self.input_remaining != 0
    }

    /// Remaining aligned DMA bytes in the active `RAMtoEXTERNAL` transfer.
    #[must_use]
    pub const fn input_remaining(&self) -> u32 {
        self.input_remaining
    }

    /// Bytes currently held in Woody's 16-byte coded audio write FIFO.
    #[must_use]
    pub const fn write_fifo_bytes(&self) -> usize {
        self.write_used * 2
    }

    /// Free byte capacity in Woody's 16-byte coded audio write FIFO.
    #[must_use]
    pub const fn write_fifo_free_bytes(&self) -> usize {
        (WRITE_HALFWORDS - self.write_used) * 2
    }

    /// Accept one 32-bit RAM word in ascending address order for the active
    /// `RAMtoEXTERNAL` transfer. If idle or if Woody's 16-byte write FIFO
    /// lacks room for every retained halfword of this word, returns `false`
    /// without consuming any part of the word (note 1). Accepting the final
    /// word latches [`AudioStatus::INPUT_DMA_COMPLETE`] and arms
    /// [`AUDIO_DMA_IN_INT1_BIT`].
    #[must_use]
    pub fn push_coded_word(&mut self, [a, b, c, d]: [u8; 4]) -> bool {
        let first = !self.skip_first;
        let second = self.input_remaining != 4 || !self.skip_last;
        let needed = usize::from(first) + usize::from(second);
        if !self.input_active() || needed > WRITE_HALFWORDS - self.write_used {
            return false;
        }
        if first {
            self.enqueue_write([a, b]);
        }
        if second {
            self.enqueue_write([c, d]);
        }
        self.input_remaining -= 4;
        self.skip_first = false;
        if self.input_remaining == 0 {
            self.skip_last = false;
            self.status = self.status.union(AudioStatus::INPUT_DMA_COMPLETE);
            self.dma_irq_pending |= AUDIO_DMA_IN_INT1_BIT;
        }
        true
    }

    fn enqueue_write(&mut self, pair: [u8; 2]) {
        self.write_fifo[(self.write_head + self.write_used) % WRITE_HALFWORDS] = pair;
        self.write_used += 1;
    }

    /// Offer one coded halfword from Woody's 16-byte write FIFO to
    /// [`top_mpeg1_audio::Audio`] at a caller-scheduled handoff event (note 2).
    /// An empty write FIFO or fewer than 2 free bytes in the decoder's
    /// 4,096-byte coded buffer leaves both unchanged and returns `false`.
    #[must_use]
    pub fn transfer_coded_halfword(&mut self) -> bool {
        if self.write_used == 0 || CODED_BYTES - self.decoder.buffered() < 2 {
            return false;
        }
        let pair = self.write_fifo[self.write_head];
        let accepted = self.decoder.push(&pair);
        debug_assert_eq!(accepted, 2);
        self.write_fifo[self.write_head] = [0; 2];
        self.write_head = (self.write_head + 1) % WRITE_HALFWORDS;
        self.write_used -= 1;
        true
    }

    /// Coded bytes currently buffered inside [`top_mpeg1_audio::Audio`].
    #[must_use]
    pub fn decoder_buffered_bytes(&self) -> usize {
        self.decoder.buffered()
    }

    /// Header of the most recently decoded MPEG-1 Layer I/II frame, if any.
    #[must_use]
    pub const fn last_header(&self) -> Option<Header> {
        self.last_header
    }

    /// Run one decode step on [`top_mpeg1_audio::Audio`] and append any decoded
    /// stereo samples to the PCM output ring (notes 2–4).
    ///
    /// Returns [`AudioDecodeStep::OutputStalled`] without advancing the decoder
    /// when fewer than [`MAX_SAMPLES`] stereo pairs are free in the PCM ring.
    pub fn step_decode(&mut self) -> AudioDecodeStep {
        if self.pcm_ring_free_samples() < MAX_SAMPLES {
            return AudioDecodeStep::OutputStalled;
        }
        let mut samples: Samples = [[0; 2]; MAX_SAMPLES];
        match self.decoder.step(&mut samples) {
            Step::NeedInput => AudioDecodeStep::NeedInput,
            Step::Skipped {
                stream_offset,
                bytes,
            } => {
                self.raise_decoder_event(AudioStatus::STREAM_DAMAGED);
                AudioDecodeStep::Skipped {
                    stream_offset,
                    bytes,
                }
            }
            Step::Frame(info) => {
                for &pair in &samples[..info.samples] {
                    self.pcm_ring[(self.pcm_head + self.pcm_used) % PCM_RING_SAMPLES] = pair;
                    self.pcm_used += 1;
                }
                let mut events = AudioStatus::FRAME_DECODED;
                if self
                    .last_header
                    .is_some_and(|prev| prev.sample_hz != info.header.sample_hz)
                {
                    events = events.union(AudioStatus::SAMPLE_RATE_CHANGED);
                }
                if info.damaged {
                    events = events.union(AudioStatus::STREAM_DAMAGED);
                }
                self.last_header = Some(info.header);
                self.raise_decoder_event(events);
                AudioDecodeStep::Frame(info)
            }
        }
    }

    /// Decoded stereo sample pairs currently buffered in the PCM output ring.
    #[must_use]
    pub const fn pcm_ring_samples(&self) -> usize {
        self.pcm_used
    }

    /// Free stereo sample pairs remaining in the PCM output ring.
    #[must_use]
    pub const fn pcm_ring_free_samples(&self) -> usize {
        PCM_RING_SAMPLES - self.pcm_used
    }

    /// Bytes currently held in Woody's 16-byte PCM read FIFO.
    #[must_use]
    pub const fn read_fifo_bytes(&self) -> usize {
        self.read_used * 4
    }

    /// Free byte capacity in Woody's 16-byte PCM read FIFO.
    #[must_use]
    pub const fn read_fifo_free_bytes(&self) -> usize {
        (READ_WORDS - self.read_used) * 4
    }

    /// Move one decoded stereo sample pair from the PCM output ring into
    /// Woody's 16-byte audio read FIFO, packed big-endian as
    /// `[left_hi, left_lo, right_hi, right_lo]` (note 3). Returns `false` if
    /// the PCM ring is empty or the read FIFO is full.
    #[must_use]
    pub fn transfer_pcm_to_read_fifo(&mut self) -> bool {
        if self.pcm_used == 0 || self.read_used == READ_WORDS {
            return false;
        }
        let [left, right] = self.pcm_ring[self.pcm_head];
        self.pcm_ring[self.pcm_head] = [0; 2];
        self.pcm_head = (self.pcm_head + 1) % PCM_RING_SAMPLES;
        self.pcm_used -= 1;

        let [l_hi, l_lo] = left.to_be_bytes();
        let [r_hi, r_lo] = right.to_be_bytes();
        self.read_fifo[(self.read_head + self.read_used) % READ_WORDS] = [l_hi, l_lo, r_hi, r_lo];
        self.read_used += 1;
        true
    }

    /// Begin an `EXTERNALtoRAM` PCM output transfer using the effective
    /// `FMVCNTL` word and sign-extended MADAM length register (`bytes - 4`,
    /// note 3). Returns the total transfer byte count. Busy, disabled,
    /// unaligned or exhausted transfers return `None` without mutating state.
    #[must_use]
    pub fn start_output(&mut self, control: u32, dma_length: u32) -> Option<u32> {
        if self.output_active()
            || control & AUDIO_DMA_OUT_ENABLE == 0
            || dma_length & INVALID_LENGTH_BITS != 0
        {
            return None;
        }
        let total = dma_length + 4;
        self.output_remaining = total;
        Some(total)
    }

    /// Cancel an active `EXTERNALtoRAM` PCM output transfer mid-stream without
    /// flushing the PCM ring or read FIFO (note 5). Does not raise
    /// [`AudioStatus::OUTPUT_DMA_COMPLETE`].
    pub fn abort_output(&mut self) {
        self.output_remaining = 0;
    }

    /// True until the final PCM word of the active `EXTERNALtoRAM` transfer is
    /// emitted.
    #[must_use]
    pub const fn output_active(&self) -> bool {
        self.output_remaining != 0
    }

    /// Remaining byte count in the active `EXTERNALtoRAM` transfer.
    #[must_use]
    pub const fn output_remaining(&self) -> u32 {
        self.output_remaining
    }

    /// Pop one 32-bit big-endian stereo PCM word from Woody's 16-byte read
    /// FIFO for the active `EXTERNALtoRAM` transfer (note 3).
    ///
    /// Returns `None` without changing state when no output transfer is active.
    /// When a transfer is active and Woody's read FIFO is empty, latches
    /// [`AudioStatus::OUTPUT_UNDERFLOW`] (and the peripheral audio interrupt if
    /// enabled) and returns `None` without decrementing `output_remaining`.
    /// Emitting the final word latches [`AudioStatus::OUTPUT_DMA_COMPLETE`]
    /// and arms [`AUDIO_DMA_OUT_INT1_BIT`].
    #[must_use]
    pub fn pop_pcm_word(&mut self) -> Option<[u8; 4]> {
        if !self.output_active() {
            return None;
        }
        if self.read_used == 0 {
            self.raise_decoder_event(AudioStatus::OUTPUT_UNDERFLOW);
            return None;
        }
        let word = self.read_fifo[self.read_head];
        self.read_fifo[self.read_head] = [0; 4];
        self.read_head = (self.read_head + 1) % READ_WORDS;
        self.read_used -= 1;

        self.output_remaining -= 4;
        if self.output_remaining == 0 {
            self.status = self.status.union(AudioStatus::OUTPUT_DMA_COMPLETE);
            self.dma_irq_pending |= AUDIO_DMA_OUT_INT1_BIT;
        }
        Some(word)
    }

    /// Current latched audio status flags.
    #[must_use]
    pub const fn status(&self) -> AudioStatus {
        self.status
    }

    /// Clear the specified status flags (write-1-to-clear semantics). Does not
    /// release Woody's latched peripheral audio interrupt line (note 4).
    pub fn clear_status(&mut self, mask: AudioStatus) {
        self.status = self.status.difference(mask);
    }

    /// Active decoder event mask eligible to assert Woody's peripheral audio
    /// interrupt latch.
    #[must_use]
    pub const fn irq_enable(&self) -> AudioStatus {
        self.irq_enable
    }

    /// Set which [`AudioStatus::DECODER_EVENTS`] latch the peripheral audio
    /// interrupt line when raised (note 4). Non-decoder bits are ignored.
    pub fn set_irq_enable(&mut self, mask: AudioStatus) {
        self.irq_enable = mask.intersection(AudioStatus::DECODER_EVENTS);
    }

    /// True while Woody's peripheral audio interrupt latch is asserted
    /// (`UNCINT-` -> CLIO `INT1` bit 2 `PDINT`, note 4).
    #[must_use]
    pub const fn interrupt_asserted(&self) -> bool {
        self.irq_pending
    }

    /// Release Woody's latched peripheral audio interrupt line (note 4).
    pub fn acknowledge_interrupt(&mut self) {
        self.irq_pending = false;
    }

    /// Consume and return the pending CLIO `INT1` edge interrupt mask for audio
    /// DMA completions ([`AUDIO_DMA_IN_INT1_BIT`] and/or
    /// [`AUDIO_DMA_OUT_INT1_BIT`], note 4).
    #[must_use]
    pub fn take_dma_interrupts(&mut self) -> u32 {
        let mask = self.dma_irq_pending;
        self.dma_irq_pending = 0;
        mask
    }

    fn raise_decoder_event(&mut self, event: AudioStatus) {
        self.status = self.status.union(event);
        if !event.intersection(self.irq_enable).is_empty() {
            self.irq_pending = true;
        }
    }
}
