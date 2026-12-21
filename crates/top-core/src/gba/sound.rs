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
