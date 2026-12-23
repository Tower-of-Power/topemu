// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance sound (S-GBA-SOUND, #470).
//!
//! # Overview
//!
//! The GBA mixes four legacy PSG generators and two timer-clocked, signed
//! 8-bit Direct Sound streams into separate left and right PWM outputs.
//! `top-gb-apu::Variant::AgbNative` supplies the PSG per #462. The GBA sound
//! layer owns Direct Sound, the final digital mix, and projection to canonical
//! 48 kHz stereo. The bus owns access alignment and open bus. The timer
//! delivers individual overflows and the DMA controller owns transfer timing.
//!
//! # Register map
//!
//! Addresses below are relative to `0x0400_0000`. Halfwords and words are
//! little-endian. Unlisted bits in decoded sound controls read zero and ignore
//! writes. PSG channel register masks and Wave RAM are in the native section
//! of `top-gb-apu`. The table is consensus [1, 2, 3].
//!
//! | Offset | Register | Fields |
//! |---|---|---|
//! | 060–07D | SOUND1–4 | CH1 sweep/duty/envelope, CH2 duty/envelope, CH3 Wave RAM control, CH4 noise; channel period/length and trigger |
//! | 080 | `SOUNDCNT_L` | [2:0] right volume, [6:4] left volume; [11:8] right and [15:12] left routing, low bit of each nibble = CH1 |
//! | 082 | `SOUNDCNT_H` | [1:0] PSG ratio; [2] A gain, [3] B gain; [8] A right, [9] A left, [10] A timer, [11] A reset; [12] B right, [13] B left, [14] B timer, [15] B reset |
//! | 084 | `SOUNDCNT_X` | [3:0] CH4..1 active (read-only), [7] master enable |
//! | 088 | SOUNDBIAS | [9:1] unsigned bias field, [15:14] PWM mode |
//! | 090–09F | `WAVE_RAM` | 16-byte window on the bank opposite the selected playing bank |
//! | 0A0–0A3 | `FIFO_A` | write port for Direct Sound A |
//! | 0A4–0A7 | `FIFO_B` | write port for Direct Sound B |
//!
//! # Behavior and quirks
//!
//! 1. **Access and power.** The read masks on L, H, X and BIAS are respectively
//!    `0xFF77`, `0x770F`, `0x008F` and `0xC3FE`. Reset strobes in H read
//!    zero and affect only their respective channel. FIFO reads use the bus's
//!    unmapped read behavior. A word at 080 updates L then H by byte lane, and
//!    a FIFO word commits once. Initialize controls, queue, pipe, and held
//!    PCM to zero, with BIAS = `0x0200`. Master-off suppresses FIFO writes,
//!    timer pops and new refill requests, and PSG control writes through 081.
//!    H, BIAS and the Wave RAM window remain writable. On the falling master
//!    edge clear the PSG controls and both FIFO queues, preserve Wave RAM,
//!    BIAS and H routing/timer selections. The #462 contract clears the low
//!    byte of H on that edge. This contract takes precedence over the agreement
//!    between NanoBoyAdvance and Mesen2 that the byte is retained (U-2648).
//!    Power-off freezes the FIFO pipe and held value in the selected
//!    model (U-2647). The mixer emits canonical silence while master is off.
//!    Consensus for masks and gating [1, 2, 3], #462 for the low byte [5].
//!
//! 2. **FIFO storage and writes.** Per channel there are 32 bytes across
//!    seven queued words and one playback word. Only the seven queued slots
//!    accept writes. On a write with seven words already queued, discard the
//!    incoming word and clear the queue. The selected model retains the
//!    pipe and held sample (U-2645, U-2647). A word commits all four bytes;
//!    any aligned byte or halfword write commits one word with the addressed
//!    lanes replaced at the next write slot. Use that slot's previous bytes
//!    for untouched lanes. The pinned NanoBoyAdvance halfword path narrows
//!    the value to eight bits before insertion and zeroes the upper byte of
//!    the addressed pair. Mesen2 instead inserts both bytes using a separate
//!    write latch. This is a provisional reference rule for narrow writes
//!    (U-2646). GBATEK describes an eight-word FIFO without separately
//!    counting the playback word. Selected behavior: NanoBoyAdvance [1, 2, 3].
//!
//! 3. **Timer overflow and pop.** H[10] and H[14] independently select Timer 0
//!    (0) or Timer 1 (1). After reloading a timer and posting its IRQ if
//!    enabled, service A then B for that timer, even if neither side routes
//!    the stream. Then propagate a count-up increment to the next timer;
//!    a cascaded Timer 1 overflow is a separate event on the same tick.
//!    Timers 2 and 3 never pop either FIFO. Each serviced FIFO snapshots
//!    the queue length for refill, loads its playback word if the pipe is
//!    empty and a queued word exists, and consumes the lowest remaining byte
//!    as signed two's-complement PCM. The new value replaces the held sample
//!    until the next pop. A fully empty pop produces zero. Mesen2 holds the
//!    last output on empty. A reset strobe clears queue indices, count and
//!    storage immediately, leaving the current pipe and held sample intact.
//!    Selected behavior: NanoBoyAdvance [2, 3, 4], reset/underflow U-2647.
//!
//! 4. **Refill request and service.** The logical post-pop low-water mark is
//!    16 available bytes. With `q` queued words and `p` pipe bytes just
//!    before the pop, the chosen model requests when `q <= 3`, including
//!    underflow. This is equivalent to at most 16 bytes remaining except if
//!    `q == 4 && p == 0`, when the request waits for the next overflow.
//!    Use the pre-pop snapshot in that case (U-2645). A FIFO A request
//!    targets DMA1; B targets DMA2. Accept when that channel is enabled with
//!    start timing 3. Use a pending activation at overflow tick + 2. Bus
//!    arbitration can delay service. No synchronous refill on the timer
//!    callback, port write, enable or reset. Coalesce repeat requests while
//!    activation or a burst is outstanding, then wait for a fresh qualifying
//!    overflow (scheduler choice, U-2649). If both become runnable together,
//!    DMA1 has priority over DMA2. A burst makes four aligned 32-bit writes
//!    to the fixed, word-aligned programmed destination (software programs
//!    A for DMA1, B for DMA2). Ignore the programmed count, width and
//!    destination advance; apply the usual source control with word stride
//!    and ordinary DMA bus timing. Post the DMA completion IRQ if enabled.
//!    With repeat set, retain the advanced source and rearm for four words.
//!    With repeat clear, disable after the burst. Unusual destinations follow
//!    the bus address rather than redirecting to the triggering port (U-2649).
//!    Consensus for forced width/count/fixed destination [1, 2]; request
//!    routing, start delay and boundary behavior follow NanoBoyAdvance [2, 4].
//!
//! 5. **Signed stereo mix.** Sample the signed native PSG generators in
//!    units given in `top-gb-apu`. For each side let `S` be the sum of its
//!    routed PSG stems and `v` its 3-bit `SOUNDCNT_L` volume. For H[1:0] =
//!    0, 1, 2, 3, use `g = 1, 2, 4, 0` respectively. The PSG contribution is
//!    `floor(S * (v + 1) * g / 32)`. Arithmetic right shift by five gives
//!    the required rounding even for a negative numerator. The prohibited
//!    ratio 3 mutes just the PSG (U-2650). Add `2 * pcm` or `4 * pcm` for
//!    each routed FIFO, according to its gain bit. No individual contribution
//!    saturates. Left/Right routing gates contribution only. Consensus for
//!    legal gains [1, 2, 3, 4], signed PSG and ratio 3 use NanoBoyAdvance [2].
//!
//! 6. **Bias and PWM.** Let `r = SOUNDBIAS[15:14]`, and use the even
//!    register value `SOUNDBIAS & 0x03FE` in 10-bit units (default 512,
//!    stored field 256). Add the bias to each side's signed mix, clamp to
//!    0..1023, then take the high `9 - r` bits. The duty code is
//!    `clamp(mix + bias, 0, 1023) >> (r + 1)`. The source PWM clock runs at
//!    16,777,216 Hz. The duty code gives the number of high clocks per
//!    period. Hold the resulting amplitude until the next latch.
//!
//!    | r | Period in master ticks | Rate (Hz) | Duty bits |
//!    |---|---:|---:|---:|
//!    | 0 | 512 | 32,768 | 9 |
//!    | 1 | 256 | 65,536 | 8 |
//!    | 2 | 128 | 131,072 | 7 |
//!    | 3 | 64 | 262,144 | 6 |
//!
//!    First latch at tick 512 after power-on. Keep the pending latch on a
//!    BIAS write. At that latch use the new mode and schedule the next
//!    strictly later multiple of its period from power-on. Close elapsed
//!    PCM intervals first. At a shared tick apply oscillator/timer edges
//!    before taking the PWM snapshot, then apply same-tick bus writes
//!    (project order pending hardware confirmation, U-2651). PWM cadence
//!    and clamp agree across [1, 2, 3]. The documented duty quantizer [1, 3]
//!    applies to the PWM code. NanoBoyAdvance exports the full 10-bit
//!    result after clamp and fixed-midpoint subtraction [2]. Its
//!    host samples therefore differ in the discarded bits (U-2651).
//!
//! 7. **Canonical 48 kHz projection (project contract [5]).** Power-on is
//!    index zero. There are exactly 375 sub-ticks per master tick on the
//!    rational grid, and 131,072 sub-ticks per 48 kHz sample. In master ticks
//!    use the shared integer boundaries `B(n) = floor(n * 131072 / 375)`
//!    (`top_audio::grid_tick`, wide intermediates). Start the held output at
//!    zero. After a PWM latch, each side's held signed PCM unit is
//!    `((duty << (r + 1)) - 512) * 64`, or zero with master disabled.
//!    Integrate held signed values over half-open `[B(n-1), B(n))` for
//!    `n >= 1`. The output index in ADR-0025 is zero-based (`i = n - 1`).
//!    Multiply each constant value by its integer overlap in master ticks,
//!    sum in signed wide area, divide by the interval width
//!    with truncation toward zero, and clamp to signed i16. Emit at `B(n)`;
//!    a PWM latch at the boundary contributes to the next interval. Retain
//!    index, partial area, PWM phase and held sample across run cuts and
//!    savestates. Master toggles and BIAS writes do not restart either grid.
//!    This is digital box integration with fixed midpoint; any analog
//!    filtering or host resampler belongs to presentation (U-2652).
//!
//! 8. **Register lanes and levels.** The holes `066–067`, `06A–06B`,
//!    `06E–06F`, `076–077`, `07A–07B`, `07E–07F`, `086–087` and `08A–08B`
//!    read zero, and `08C–08F` and the FIFO ports are not decoded, following
//!    the board table [6]. CH3 gain applies to the latched nibble as soon as
//!    it is written; CH3 is silent until its first fetch after power-on and
//!    CH4 until its first LFSR clock (U-2653, U-2654).
//!
//! # Independent test vectors
//!
//! Expected values are arithmetic/protocol vectors for the stated contract.
//! Set up each independently, with master enabled and bias at reset unless
//! specified. Pairs are (left, right).
//!
//! 1. Write H = `0xFFFF` with data queued on both sides. Read H = `0x770F`
//!    and both queues empty. Write L and BIAS = `0xFFFF`; read `0xFF77`
//!    and `0xC3FE` respectively. Clear master; L = 0, H = `0x7700`,
//!    X = 0, BIAS = `0xC3FE`.
//! 2. A uses Timer 0, B Timer 1. Queue `0x7FFF8001` on A and
//!    `0x000000FE` on B. Timer 2 or 3 changes neither held sample.
//!    Five Timer 0 overflows yield A = 1, -128, -1, 127, 0. One Timer 1
//!    overflow yields B = -2. Muting routing has no effect on consumption.
//! 3. With A holding four queued words and an empty pipe, first Timer 0
//!    overflow leaves three queued words and three pipe bytes, no request.
//!    The second leaves three queued words and two pipe bytes and requests
//!    DMA1. A and B on Timer 0, both initially at three queued words,
//!    request DMA1 then DMA2 on the same overflow.
//! 4. Set A to Timer 1 and B to Timer 0, both empty. Cascade Timer 1 from
//!    Timer 0 with Timer 1 at `0xFFFF`. Record B's pop/request first, then
//!    A's. Both are at the same tick and DMA1 wins simultaneous service.
//! 5. DMA1 programmed with source increment, count 1, width 16, nonfixed
//!    destination mode, repeat and IRQ, destination `0x0400_00A0`.
//!    Empty A requests at tick 100. DMA1 becomes runnable at 102 and
//!    writes four words from source offsets 0, 4, 8, 12 to `FIFO_A`; IRQ
//!    follows the fourth write. Source advances by 16, count rearms to 4.
//!    With repeat clear, the same burst disables DMA1 after completion.
//! 6. Queue `0x04030201` on A and clock once (held 1). Reset A. The next
//!    four pops yield 2, 3, 4, 0. Starting with an empty pipe, the eighth
//!    consecutive word write clears seven queued words and is discarded.
//! 7. At quarter PSG ratio, route stems -8 and -16 to left at volume code
//!    2, and +120 to right at code 7. Left PSG = -3; right PSG = 30.
//!    Route A = -128 at half gain to left and B = +127 at full gain to
//!    right. Biased values are (253, 1050), clipped to (253, 1023).
//!    Mode 0 codes are (126, 511); signed holds are (-16640, 32640).
//!    Independently, S = -8 at volume code 0 and quarter ratio gives -1.
//! 8. Both full-gain FIFOs = -128 routed left; no PSG; bias 510, mode 3.
//!    Clamped left value and duty are both 0, signed hold -32768. In a
//!    separate case bias 512 and silent inputs yield duty 256, 128, 64,
//!    32 in the four modes, each yielding signed hold zero.
//! 9. Mode 0 pending latch at 512, write mode 3 at 500. Latch uses mode 3
//!    at 512 and next at 576. B(0..4) = 0, 349, 699, 1048, 1398;
//!    B(375) = 131072. Start hold 0 then latch (192, -192) at tick 512
//!    and keep it through 1048. First three canonical pairs are (0, 0),
//!    (102, -102), (192, -192). A new hold at 699 contributes only from
//!    sample 3 onward. Splitting at tick 600 must preserve the same area.
//! 10. Reset `FIFO_A`, then halfword-write `0x8123` at `0x0400_00A2`. Under
//!     the provisional narrow-store rule the four pops are 0, 0, 35, 0.
//!     At a fresh reset, byte-write `0x80` at `0x0400_00A1`. The pops
//!     are 0, -128, 0, 0. Each store commits exactly one word.
//!
//! # Known unknowns
//!
//! - [U-2645](../../../../docs/unknowns/U-2645-gba-fifo-depth-and-refill.md) — FIFO capacity and refill comparator.
//! - [U-2646](../../../../docs/unknowns/U-2646-gba-fifo-narrow-writes.md) — narrow writes and retained lanes.
//! - [U-2647](../../../../docs/unknowns/U-2647-gba-fifo-reset-and-underflow.md) — queue reset, pipe and hold.
//! - [U-2648](../../../../docs/unknowns/U-2648-gba-sound-master-disable.md) — H retention at master-off.
//! - [U-2649](../../../../docs/unknowns/U-2649-gba-sound-dma-handshake.md) — pending DMA requests and destination mismatches.
//! - [U-2650](../../../../docs/unknowns/U-2650-gba-prohibited-psg-gain.md) — reserved PSG gain.
//! - [U-2651](../../../../docs/unknowns/U-2651-gba-pwm-latch.md) — PWM phase, collisions and quantizer evidence.
//! - [U-2652](../../../../docs/unknowns/U-2652-gba-analog-output.md) — analog bias and filtering.
//! - [U-2653](../../../../docs/unknowns/U-2653-gba-wave-live-bank.md) — native PSG wave timing.
//! - [U-2654](../../../../docs/unknowns/U-2654-gba-psg-live-envelope.md) — native PSG live envelope and DAC gate timing.
//!
//! # References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm), pinned `gbatek.htm:1905–1953,
//!    2017–2187,2292–2369` (registers, word FIFO description, bias and PWM).
//! 2. [NanoBoyAdvance 55b5cf0ae3d9](https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354).
//!    Under `src/nba/src/`: `bus/io.cc:62–123,198,438–491,573–582,653–671`;
//!    `hw/apu/apu.cc:25–39,71–104,153–203`, `hw/apu/registers.cc:31–124,141–174`,
//!    `hw/apu/registers.hh:69–81`, `hw/apu/channel/fifo.hh:14–54,75–83`.
//! 3. [Mesen2 b9fa69ddc6d0](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2),
//!    `Core/GBA/APU/GbaApu.cpp:96–173,345–473`, `GbaApuFifo.h:8–66`
//!    in the same directory (differential reference).
//! 4. NanoBoyAdvance [2], `hw/timer/timer.cc:226–249`,
//!    `hw/dma/dma.cc:89–132,166–182,231–260,337–354`;
//!    [mGBA c63a312f61a6](https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c),
//!    `src/gba/audio.c:306–339,351–399` (pre-pop threshold and gain).
//! 5. Tower of Power, #462 in `crates/top-gb-apu/src/lib.rs`,
//!    `top_audio::grid_tick`, ADR-0002 and ADR-0005.
//! 6. Tower of Power, `crates/top-core/src/gba/board.rs`, I/O register map and
//!    quirk 3.

use top_agb_ppu::ports::{Mmio, MmioReply};
use top_audio::grid_tick;
use top_bus::Size;
use top_gb_apu::{AgbApu, PsgStems};
use top_state::{MemBlock, StateError, Stateful, pod_struct};
use top_time::gba::{GbaCut, GbaTimebase, MasterCycle};

use crate::ports::{FifoRequests, TimerId};

/// Master-cycle rate, for the 48 kHz window boundaries `B(n)`.
const MASTER_HZ: u64 = 16_777_216;
/// Master cycles per PSG tick.
const APU_TICK: u64 = 8;
const FIRST_LATCH: u64 = 512;
const BIAS_RESET: u16 = 0x0200;
const BIAS_MASK: u16 = 0xc3fe;
const CNT_H_MASK: u16 = 0x770f;
const FIFO_WORDS: u8 = 7;
const FIFO_A: u16 = 0xa0;
const FIFO_END: u16 = 0xa8;

/// One Direct Sound stream: seven writable words and the playback word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectFifo {
    words: [u32; 7],
    read: u8,
    count: u8,
    /// Unplayed bytes of the playback word, the next one lowest.
    pipe: u32,
    pipe_bytes: u8,
    sample: i8,
}

pod_struct!(DirectFifo {
    1 => words: [u32; 7], 2 => read: u8, 3 => count: u8, 4 => pipe: u32,
    5 => pipe_bytes: u8, 6 => sample: i8,
});

impl DirectFifo {
    /// Queue, pipe and held PCM start at zero (note 1).
    const COLD: Self = Self {
        words: [0; 7],
        read: 0,
        count: 0,
        pipe: 0,
        pipe_bytes: 0,
        sample: 0,
    };

    /// Words waiting behind the playback word.
    #[must_use]
    pub const fn queued_words(&self) -> u8 {
        self.count
    }

    #[must_use]
    pub const fn pipe_bytes(&self) -> u8 {
        self.pipe_bytes
    }

    /// The held PCM value.
    #[must_use]
    pub const fn sample(&self) -> i8 {
        self.sample
    }

    fn clear(&mut self) {
        self.words = [0; 7];
        self.read = 0;
        self.count = 0;
    }

    /// Commit one word, replacing the `mask` lanes of the next write slot.
    fn write(&mut self, value: u32, mask: u32) {
        if self.count == FIFO_WORDS {
            self.clear();
            return;
        }
        let slot = &mut self.words[usize::from((self.read + self.count) % FIFO_WORDS)];
        *slot = (*slot & !mask) | (value & mask);
        self.count += 1;
    }

    /// Consume one sample. Returns the refill request, judged before the pop.
    fn pop(&mut self) -> bool {
        let request = self.count <= 3;
        if self.pipe_bytes == 0 && self.count != 0 {
            self.pipe = self.words[usize::from(self.read)];
            self.pipe_bytes = 4;
            self.read = (self.read + 1) % FIFO_WORDS;
            self.count -= 1;
        }
        if self.pipe_bytes == 0 {
            self.sample = 0;
        } else {
            self.sample = i8::from_le_bytes([self.pipe.to_le_bytes()[0]]);
            self.pipe >>= 8;
            self.pipe_bytes -= 1;
        }
        request
    }

    const fn valid(&self) -> bool {
        self.read < FIFO_WORDS && self.count <= FIFO_WORDS && self.pipe_bytes <= 3
    }
}

/// Everything in the `GBAS` chunk. The PSG is the separate `AGBP` chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundState {
    cnt_h: u16,
    bias: u16,
    fifos: [DirectFifo; 2],
    /// PSG ticks already run; tick `k` is at master cycle `8k`.
    psg_ticks: u64,
    /// Oscillator cycle of the pending PWM latch.
    next_latch: u64,
    /// Signed PCM level of the last PWM latch, left then right.
    hold: [i16; 2],
    /// Reference master periods minus oscillator cycles (time spent in STOP).
    offset: u64,
    stopped: bool,
    /// Reference master period up to which `area` is integrated.
    at: u64,
    /// Closed 48 kHz windows.
    index: u64,
    area: [i64; 2],
    /// Window `index` is closed and waits for its emission edge.
    pending: bool,
    frame: [i16; 2],
}

pod_struct!(SoundState {
    1 => cnt_h: u16, 2 => bias: u16, 3 => fifos: [DirectFifo; 2], 4 => psg_ticks: u64,
    5 => next_latch: u64, 6 => hold: [i16; 2], 7 => offset: u64, 8 => stopped: bool,
    9 => at: u64, 10 => index: u64, 11 => area: [i64; 2], 12 => pending: bool,
    13 => frame: [i16; 2],
});

impl SoundState {
    pub const COLD: Self = Self {
        cnt_h: 0,
        bias: BIAS_RESET,
        fifos: [DirectFifo::COLD; 2],
        psg_ticks: 0,
        next_latch: FIRST_LATCH,
        hold: [0; 2],
        offset: 0,
        stopped: false,
        at: 0,
        index: 0,
        area: [0; 2],
        pending: false,
        frame: [0; 2],
    };

    /// Whether this state can sit at a board cut, where `tick` is the next
    /// oscillator cycle and `edge` the exclusive reference edge: every earlier
    /// sample and latch is done and none of the later ones.
    pub fn valid_at(&self, tick: u64, edge: u64, power: crate::power::Power) -> bool {
        let published = self.index.saturating_sub(u64::from(self.pending));
        let psg = tick.saturating_sub(1) / APU_TICK..=tick / APU_TICK;
        published == edge.saturating_sub(1) / GbaTimebase::AUDIO_SAMPLE
            && psg.contains(&self.psg_ticks)
            && (tick..=tick.saturating_add(FIRST_LATCH)).contains(&self.next_latch)
            // Debugger MMIO names the next oscillator period at a sub-cycle cut.
            && self.at <= edge.div_ceil(GbaTimebase::MASTER_CYCLE)
            && self.stopped == power.waiting()
            && if self.stopped {
                self.offset <= power.offset / GbaTimebase::MASTER_CYCLE
            } else {
                self.offset == power.offset / GbaTimebase::MASTER_CYCLE
            }
    }
}

/// A canonical 48 kHz pair. `index` is zero-based (ADR-0025).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcmSample {
    pub index: u64,
    pub frame: [i16; 2],
}

/// Per-source levels for the audio panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoundStems {
    /// Native signed PSG levels before routing, CH1 to CH4.
    pub psg: [i16; 4],
    /// Held Direct Sound samples A and B.
    pub direct: [i8; 2],
    /// Routed, scaled share of each of the six sources in the left and right
    /// mix, in 1/32 of a mix unit. CH1 to CH4, then A and B.
    pub routed: [[i32; 2]; 6],
}

/// PSG ratio of `SOUNDCNT_H[1:0]`, in quarters.
const fn psg_ratio(cnt_h: u16) -> i32 {
    [1, 2, 4, 0][(cnt_h & 3) as usize]
}

/// Each source's share of the mix in 1/32 units, PSG first.
fn routed_shares(stems: &PsgStems, cnt_h: u16, pcm: [i8; 2]) -> [[i32; 2]; 6] {
    let ratio = psg_ratio(cnt_h);
    core::array::from_fn(|source| {
        core::array::from_fn(|side| {
            if let Some(channel) = stems.channels.get(source) {
                let bit = if side == 0 { source + 4 } else { source };
                if stems.routing & (1 << bit) == 0 {
                    0
                } else {
                    i32::from(channel[side]) * i32::from(stems.volumes[side]) * ratio
                }
            } else {
                let fifo = source - 4;
                // A uses bits 9 (left), 8 (right) and 2 (gain); B 13, 12 and 3.
                let routed = cnt_h & (1 << (9 - side + 4 * fifo)) != 0;
                let gain = if cnt_h & (4 << fifo) != 0 { 4 } else { 2 };
                if routed {
                    32 * gain * i32::from(pcm[fifo])
                } else {
                    0
                }
            }
        })
    })
}

/// The signed stereo mix in 10-bit units, before bias. The PSG sum is floored
/// once per side.
fn mix(stems: &PsgStems, cnt_h: u16, pcm: [i8; 2]) -> [i32; 2] {
    let shares = routed_shares(stems, cnt_h, pcm);
    mix_shares(&shares)
}

fn mix_shares(shares: &[[i32; 2]; 6]) -> [i32; 2] {
    core::array::from_fn(|side| {
        let psg: i32 = shares[..4].iter().map(|share| share[side]).sum();
        let direct: i32 = shares[4..].iter().map(|share| share[side]).sum();
        (psg >> 5) + (direct >> 5)
    })
}

/// Bias, clamp, PWM duty code and the signed PCM level it holds.
fn pwm_level(mix: i32, bias: u16) -> i16 {
    let shift = u32::from(bias >> 14) + 1;
    let duty = (mix + i32::from(bias & 0x03fe)).clamp(0, 1023) >> shift;
    // In range: the duty code spans 0..=1023 >> shift.
    i16::try_from(((duty << shift) - 512) * 64).unwrap_or(0)
}

const fn latch_period(bias: u16) -> u64 {
    512 >> (bias >> 14)
}

/// `B(n)`, the end of window `n` in reference master periods.
fn boundary(index: u64) -> u64 {
    grid_tick(index, MASTER_HZ)
}

/// The FIFO behind an MMIO offset.
const fn fifo_of(offset: u16) -> Option<usize> {
    if offset >= FIFO_A && offset < FIFO_END {
        Some(((offset - FIFO_A) / 4) as usize)
    } else {
        None
    }
}

/// Source contributions sampled at the PWM latch, before guest I/O on the
/// same edge can change the mixer registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorPwm {
    shares: [[i32; 2]; 6],
    bias: u16,
    powered: bool,
}

/// Presentation mixer. Its integration state is session-owned and never
/// enters canonical audio, movie evidence or a savestate.
pub struct SoundMonitor(Sound);

impl SoundMonitor {
    #[must_use]
    pub const fn new(sound: &Sound) -> Self {
        Self(*sound)
    }

    /// Consume an accepted edge, publishing before any same-edge level change.
    pub fn advance(
        &mut self,
        at: GbaCut,
        sound: &Sound,
        pwm: Option<MonitorPwm>,
        mask: u8,
    ) -> Option<PcmSample> {
        let sample = if self.0.next_sample_edge() == at {
            self.0.publish_sample(at)
        } else {
            None
        };
        self.0.integrate(sound.state.at);
        self.0.state.stopped = sound.state.stopped;
        if !sound.psg.enabled() {
            self.0.state.hold = [0; 2];
        } else if let Some(pwm) = pwm {
            let mut shares = pwm.shares;
            for (index, share) in shares.iter_mut().enumerate() {
                if mask & (1 << index) == 0 {
                    *share = [0; 2];
                }
            }
            self.0.state.hold = if pwm.powered && mask != 0 {
                mix_shares(&shares).map(|level| pwm_level(level, pwm.bias))
            } else {
                [0; 2]
            };
        }
        sample
    }
}

/// Board sound: the native PSG, Direct Sound, the PWM mixer and the 48 kHz
/// integrator. The caller delivers edges in the ADR-0034 same-edge order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    psg: AgbApu,
    state: SoundState,
}

impl Default for Sound {
    fn default() -> Self {
        Self::power_on()
    }
}

impl Sound {
    #[must_use]
    pub fn power_on() -> Self {
        Self {
            psg: AgbApu::power_on([[0; 16]; 2]),
            state: SoundState::COLD,
        }
    }

    /// In-run reset. The 48 kHz grid, the open window, pending sample and Wave
    /// RAM survive.
    pub fn reset(&mut self, at: MasterCycle) {
        self.reset_period(at, self.reference(at));
    }

    pub fn reset_at(&mut self, at: MasterCycle, cut: GbaCut) {
        self.reset_period(at, cut.edge() / GbaTimebase::MASTER_CYCLE);
    }

    fn reset_period(&mut self, at: MasterCycle, period: u64) {
        self.integrate(period);
        let banks = *self.psg.wave_banks();
        self.psg = AgbApu::power_on(banks);
        let old = self.state;
        self.state = SoundState {
            psg_ticks: at.0 / APU_TICK,
            next_latch: (at.0 / FIRST_LATCH + 1) * FIRST_LATCH,
            offset: old.offset,
            stopped: old.stopped,
            at: old.at,
            index: old.index,
            area: old.area,
            pending: old.pending,
            frame: old.frame,
            ..SoundState::COLD
        };
    }

    /// The `AGBP` component.
    #[must_use]
    pub const fn psg(&self) -> &AgbApu {
        &self.psg
    }

    /// State restore of the `AGBP` component.
    pub const fn psg_mut(&mut self) -> &mut AgbApu {
        &mut self.psg
    }

    /// Direct Sound A (0) or B (1).
    #[must_use]
    pub const fn fifo(&self, channel: usize) -> &DirectFifo {
        &self.state.fifos[channel]
    }

    /// The next PWM latch.
    #[must_use]
    pub const fn next_deadline(&self) -> Option<MasterCycle> {
        Some(MasterCycle(self.state.next_latch))
    }

    /// Run the PSG up to and including the tick at `at`.
    pub fn clock_psg(&mut self, at: MasterCycle) {
        let ticks = at.0 / APU_TICK;
        if ticks > self.state.psg_ticks {
            self.psg.advance(ticks - self.state.psg_ticks);
            self.state.psg_ticks = ticks;
        }
    }

    /// A timer overflow after its reload and IRQ request: A pops, then B.
    pub fn timer_overflow(&mut self, _at: MasterCycle, timer: TimerId) -> FifoRequests {
        let mut requests = FifoRequests::default();
        if !self.psg.enabled() {
            return requests;
        }
        let cnt_h = self.state.cnt_h;
        let timer = timer as u16;
        // H[10] selects the timer of A, H[14] that of B.
        if (cnt_h >> 10) & 1 == timer {
            requests.a = self.state.fifos[0].pop();
        }
        if (cnt_h >> 14) & 1 == timer {
            requests.b = self.state.fifos[1].pop();
        }
        requests
    }

    pub fn monitor_pwm(&self) -> MonitorPwm {
        MonitorPwm {
            shares: self.stems().routed,
            bias: self.state.bias,
            powered: self.psg.enabled(),
        }
    }

    /// The pending PWM latch, at `at == next_deadline()`. Returns the level
    /// held until the next one.
    pub fn latch_pwm(&mut self, at: MasterCycle) -> [i16; 2] {
        debug_assert_eq!(at.0, self.state.next_latch);
        self.clock_psg(at);
        self.integrate(self.reference(at));
        let hold = if self.psg.enabled() {
            let samples = self.state.fifos.map(|fifo| fifo.sample);
            mix(&self.psg.current_stems(), self.state.cnt_h, samples)
                .map(|level| pwm_level(level, self.state.bias))
        } else {
            [0; 2]
        };
        self.state.hold = hold;
        let period = latch_period(self.state.bias);
        self.state.next_latch = (at.0 / period + 1) * period;
        hold
    }

    /// A CPU or DMA access, offsets from `0x0400_0000`. Writes commit lanes in
    /// increasing address order; a FIFO store commits one word at once.
    pub fn mmio(&mut self, at: MasterCycle, op: Mmio) -> MmioReply {
        match op {
            Mmio::Read { offset, size } => {
                self.clock_psg(at);
                self.view(&self.psg, offset, size)
            }
            Mmio::Write {
                offset,
                size,
                value,
            } => {
                self.clock_psg(at);
                if let Some(channel) = fifo_of(offset) {
                    self.write_fifo(channel, offset, size, value);
                } else {
                    for (lane, byte) in (0..size as u16).zip(value.to_le_bytes()) {
                        self.write_byte(at, offset + lane, byte);
                    }
                }
                MmioReply::default()
            }
        }
    }

    /// The read `mmio` would return at `at`, without changing anything.
    #[must_use]
    pub fn peek(&self, at: MasterCycle, offset: u16, size: Size) -> MmioReply {
        let mut psg = self.psg;
        psg.advance((at.0 / APU_TICK).saturating_sub(self.state.psg_ticks));
        self.view(&psg, offset, size)
    }

    fn view(&self, psg: &AgbApu, offset: u16, size: Size) -> MmioReply {
        let mut reply = MmioReply::default();
        for lane in 0..size as u16 {
            let address = offset + lane;
            let byte = match address {
                0x82 => self.state.cnt_h.to_le_bytes()[0],
                0x83 => self.state.cnt_h.to_le_bytes()[1],
                0x88 => self.state.bias.to_le_bytes()[0],
                0x89 => self.state.bias.to_le_bytes()[1],
                0x86 | 0x87 | 0x8a | 0x8b => 0,
                0x60..=0x85 | 0x90..=0x9f => psg.peek_reg(address.to_le_bytes()[0]),
                _ => continue,
            };
            reply.value |= u32::from(byte) << (8 * lane);
            reply.decoded_lanes |= 1 << lane;
        }
        reply
    }

    fn write_fifo(&mut self, channel: usize, offset: u16, size: Size, value: u32) {
        if !self.psg.enabled() {
            return;
        }
        let (value, mask) = match size {
            Size::Long => (value, u32::MAX),
            // A halfword store keeps its low byte and zeroes the other (U-2646).
            Size::Word => {
                let shift = 8 * u32::from(offset & 2);
                ((value & 0xff) << shift, 0xffff << shift)
            }
            Size::Byte => {
                let shift = 8 * u32::from(offset & 3);
                ((value & 0xff) << shift, 0xff << shift)
            }
        };
        self.state.fifos[channel].write(value, mask);
    }

    fn write_byte(&mut self, at: MasterCycle, offset: u16, value: u8) {
        let [cnt_low, cnt_high] = self.state.cnt_h.to_le_bytes();
        let [bias_low, bias_high] = self.state.bias.to_le_bytes();
        let [mask_low, mask_high] = CNT_H_MASK.to_le_bytes();
        let [bias_mask_low, bias_mask_high] = BIAS_MASK.to_le_bytes();
        match offset {
            0x82 => self.state.cnt_h = u16::from_le_bytes([value & mask_low, cnt_high]),
            0x83 => {
                self.state.cnt_h = u16::from_le_bytes([cnt_low, value & mask_high]);
                if value & 0x08 != 0 {
                    self.state.fifos[0].clear();
                }
                if value & 0x80 != 0 {
                    self.state.fifos[1].clear();
                }
            }
            0x84 => self.write_master(at, value),
            0x88 => self.state.bias = u16::from_le_bytes([value & bias_mask_low, bias_high]),
            0x89 => self.state.bias = u16::from_le_bytes([bias_low, value & bias_mask_high]),
            0x60..=0x81 | 0x90..=0x9f => self.psg.write_reg(offset.to_le_bytes()[0], value),
            _ => {}
        }
    }

    fn write_master(&mut self, at: MasterCycle, value: u8) {
        let was_enabled = self.psg.enabled();
        self.psg.write_reg(0x84, value);
        if was_enabled && !self.psg.enabled() {
            // Silence starts at this edge; the pipe and held sample freeze.
            self.integrate(self.reference(at));
            self.state.hold = [0; 2];
            for fifo in &mut self.state.fifos {
                fifo.clear();
            }
            self.state.cnt_h &= 0xff00;
        }
    }

    fn reference(&self, at: MasterCycle) -> u64 {
        self.state.offset.saturating_add(at.0)
    }

    /// Integrate the held level over `[at, to)`, closing windows on the way.
    fn integrate(&mut self, to: u64) {
        let state = &mut self.state;
        while state.at < to {
            let start = boundary(state.index);
            let end = boundary(state.index + 1);
            let next = to.min(end);
            if !state.stopped {
                // A span never exceeds one window.
                let span = i64::try_from(next - state.at).unwrap_or(0);
                for (area, level) in state.area.iter_mut().zip(state.hold) {
                    *area += i64::from(level) * span;
                }
            }
            state.at = next;
            if next == end {
                debug_assert!(!state.pending, "publish the pending sample first");
                let width = i64::try_from(end - start).unwrap_or(1);
                state.frame = state.area.map(|area| {
                    let mean = (area / width).clamp(i16::MIN.into(), i16::MAX.into());
                    i16::try_from(mean).unwrap_or(0)
                });
                state.area = [0; 2];
                state.index += 1;
                state.pending = true;
            }
        }
    }

    pub fn next_area_edge(&self) -> GbaCut {
        GbaCut::new(if self.state.pending {
            u64::MAX
        } else {
            crate::bus::reference(boundary(self.state.index + 1))
        })
    }

    pub fn close_area(&mut self, at: GbaCut) {
        if self.next_area_edge() == at {
            self.integrate(at.edge() / GbaTimebase::MASTER_CYCLE);
        }
    }

    /// Reference edge of the next sample to publish.
    #[must_use]
    pub const fn next_sample_edge(&self) -> GbaCut {
        let number = self.state.index + !self.state.pending as u64;
        GbaCut::new(number.saturating_mul(GbaTimebase::AUDIO_SAMPLE))
    }

    /// Reference edge of the next window to close or sample to publish.
    #[must_use]
    pub fn next_window_edge(&self) -> u64 {
        let sample = self.next_sample_edge().edge();
        sample.min(self.next_area_edge().edge())
    }

    /// Publish the sample due at or before `at`: sample `n` (one-based) leaves
    /// at edge `n * 131_072`. Also runs while stopped.
    pub fn publish_sample(&mut self, at: GbaCut) -> Option<PcmSample> {
        if !self.state.pending {
            let end = boundary(self.state.index + 1);
            self.integrate(end.min(at.edge() / GbaTimebase::MASTER_CYCLE));
        }
        if !self.state.pending || at < self.pending_edge() {
            return None;
        }
        self.state.pending = false;
        Some(PcmSample {
            index: self.state.index - 1,
            frame: self.state.frame,
        })
    }

    const fn pending_edge(&self) -> GbaCut {
        GbaCut::new(self.state.index.saturating_mul(GbaTimebase::AUDIO_SAMPLE))
    }

    /// The oscillator stops at `at`: PSG and PWM freeze with it and the sample
    /// grid carries silence.
    pub fn enter_stop(&mut self, at: MasterCycle) {
        self.stop_period(self.reference(at));
    }

    pub fn enter_stop_at(&mut self, at: GbaCut) {
        self.stop_period(at.edge() / GbaTimebase::MASTER_CYCLE);
    }

    fn stop_period(&mut self, period: u64) {
        self.integrate(period);
        self.state.stopped = true;
    }

    /// Oscillator cycle `at` resumes on the reference edge `resumed`, which
    /// lies on the 375-edge grid. Publish the samples due before it first.
    pub fn leave_stop(&mut self, at: MasterCycle, resumed: GbaCut) {
        debug_assert!(self.state.stopped);
        debug_assert_eq!(resumed.edge() % GbaTimebase::MASTER_CYCLE, 0);
        let unit = resumed.edge() / GbaTimebase::MASTER_CYCLE;
        self.integrate(unit);
        self.state.offset = unit.saturating_sub(at.0);
        self.state.stopped = false;
    }

    /// Current per-source levels. All zero while the master enable is off.
    #[must_use]
    pub fn stems(&self) -> SoundStems {
        if !self.psg.enabled() {
            return SoundStems::default();
        }
        let psg = self.psg.current_stems();
        let direct = self.state.fifos.map(|fifo| fifo.sample);
        SoundStems {
            psg: self.psg.stem_levels(),
            direct,
            routed: routed_shares(&psg, self.state.cnt_h, direct),
        }
    }
}

impl Stateful for Sound {
    type Scalars = SoundState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"GBAS";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut SoundState) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &SoundState) {
        self.state = *src;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &SoundState, (): &()) -> Result<(), StateError> {
        let window = boundary(s.index)..boundary(s.index.saturating_add(1));
        let valid = s.cnt_h & !CNT_H_MASK == 0
            && s.bias & !BIAS_MASK == 0
            && s.fifos.iter().all(DirectFifo::valid)
            && s.next_latch != 0
            && s.next_latch % 64 == 0
            && s.hold.iter().all(|&level| level % 64 == 0)
            && window.contains(&s.at)
            && s.area
                .iter()
                .all(|&area| area.unsigned_abs() <= 32_768 * 350)
            && (!s.pending || s.index != 0);
        if valid {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
