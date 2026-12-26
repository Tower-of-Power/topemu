// SPDX-License-Identifier: MPL-2.0
//! Yamaha YM2151 (OPM) FM sound generator and YM3012 digital interface.
//!
//! # Used in
//!
//! Atari 7800 XM expansion and Yamaha SFG-01 (MSX). XM host address decoding,
//! clock selection, and mono mixing belong to the board. The chip accepts
//! master clocks and exposes two independent outputs. The XM reference uses
//! 3,579,544 Hz (twice 1,789,772 Hz), for 55,930.375 stereo frames per second.
//! The Yamaha nominal clock is 3.579545 MHz. [1] official (period document),
//! [2] single-source (A7800), [10] single-source (board documentation).
//!
//! # Overview
//!
//! Eight channels each have four sine operators, one of eight routing
//! algorithms, and two independent output enables. The shared LFO affects
//! pitch (PM) and amplitude (AM). Channel 7 (zero-based) can replace its last
//! operator's sine with noise. Two programmable timers share an active-low IRQ
//! pin. CT1 and CT2 are auxiliary digital outputs. There are 32 internal slots
//! per stereo frame at two master clocks per slot. The XM profile computes
//! one sample pair per 64 master clocks. It preserves the register-visible and
//! sample-level rules below. Pin-level write strobes and diagnostic readout
//! are tracked in U-1854 and U-1855. [1][3][4][5] official (period
//! document), hw-measured (pin timing), and consensus (frame divider).
//!
//! Confidence is high for official period documents, measured behavior
//! and independent agreement within the stated scope. A single-source
//! rule has medium confidence as a hardware description and specifies the
//! named emulator profile. Unmeasured scheduler conventions and unknowns
//! have low hardware confidence.
//!
//! # Register / port map
//!
//! Select the two chip ports with A0. The address latch stays selected across
//! data transfers. There is no ordinary register readback. A status read has
//! no acknowledge side effect. In the XM reference, CNTRL1 bit 7 enables the
//! two addresses below. This enable gates bus access. The YM runs on its
//! own clock, and the A7800 XM connects neither IRQ nor CT to the host.
//! A7800's header comment labels the status address differently from its
//! actual decode. js7800 returns zero for an enabled read at $0460 and
//! synthesizes some reads during detection. The XM profile follows A7800's
//! executable decode. MAME also uses A0=1 for status, but enables the YM
//! with a latched $84 write in its board model. [2][3][5][8][9]
//! single-source (A7800 XM decode), consensus (chip port selection).
//!
//! ```text
//! A0   XM address   Read                         Write
//! 0    $0460        $FF                          Set 8-bit register address
//! 1    $0461        D7 BUSY, D1 TB, D0 TA        Write selected register
//! ```
//!
//! D6–D2 of status are zero in normal operation. D7 reads zero in the XM
//! profile because A7800 accepts all writes without modeling BUSY. MAME/ymfm
//! also accepts writes during BUSY, but raises a status indication for 64
//! master clocks after each data write. U-1854 tracks actual write acceptance
//! and bus timing. [3][5] single-source (A7800 XM profile), single-source
//! (MAME comparison).
//!
//! All numbers below are hexadecimal addresses with bit indices in decimal.
//! A channel number is the low three address bits. For the operator groups,
//! address bits 4–3 select M1, M2, C1, C2 in that order. The key mask has
//! a different order. Unlisted bits have no effect in the XM profile.
//! [1][3][5][7] official (period document) and consensus (field layout).
//!
//! ```text
//! Register   Write fields
//! 01         D1 hold LFO phase at zero. Diagnostic bits in note 9
//! 08         D6 C2, D5 M2, D4 C1, D3 M1 key levels, D2–0 channel
//! 0F         D7 noise enable, D4–0 noise frequency N
//! 10         D7–0 Timer A reload bits 9–2
//! 11         D1–0 Timer A reload bits 1–0
//! 12         D7–0 Timer B reload
//! 14         D7 CSM, D5/D4 clear B/A flags, D3/D2 enable B/A flags,
//!            D1/D0 run B/A
//! 18         D7–4 LFO rate exponent, D3–0 LFO rate fraction
//! 19         D7 selects PM depth (1) or AM depth (0), D6–0 depth
//! 1B         D7 CT2, D6 CT1, D1–0 waveform (saw, square, triangle, noise)
//! 20–27      D7 right, D6 left, D5–3 M1 feedback, D2–0 algorithm
//! 28–2F      D6–4 octave, D3–0 note code (together KC)
//! 30–37      D7–2 key fraction KF (1/64 semitone units)
//! 38–3F      D6–4 pitch modulation sensitivity PMS, D1–0 AM sensitivity AMS
//! 40–5F      D6–4 fine detune DT1, D3–0 multiplier MUL
//! 60–7F      D6–0 total level TL
//! 80–9F      D7–6 key scale KS, D4–0 attack rate AR
//! A0–BF      D7 operator AM enable, D4–0 first decay rate D1R
//! C0–DF      D7–6 coarse detune DT2, D4–0 second decay rate D2R
//! E0–FF      D7–4 decay level D1L, D3–0 release rate RR
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Time and reset
//!
//! At a frame boundary in the XM profile, clock the envelope divider, sample
//! all operators and mix both sides, then advance the LFO and the channel-7
//! noise. Advance each operator's phase using the new PM, then resolve the
//! CSM key pulse. The sample just emitted uses the prior AM, phase and noise
//! bit. Phase, envelopes, histories and LFO continue for muted channels.
//! Service master-clock deadlines before same-clock frame synthesis and
//! transfer the host byte after advancing through the transfer timestamp.
//! This defines a deterministic tie order for the sample model (U-1857).
//! Keep partial master-clock time across calls. No output rate, host clock,
//! wall time or audio callback cadence changes chip state.
//! [3] single-source (A7800 frame sequence and synchronization), with
//! a scheduler convention for equal timestamps.
//!
//! Cold reset starts with address zero, all operators Off at attenuation
//! 1023, and zero phase, key latches, feedback, MEM, envelope divider/count,
//! LFO phase/dividers/depths/output, CSM request, audio-noise register and
//! audio-noise fraction. Seed the separate LFO noise history as in note 6. Both timers stop with reload and status zero, IRQ deasserts,
//! and CT outputs go low. Register defaults are zero, including both pans
//! disabled (ymfm enables both). MUL 0 means half rate and reset KC/KF
//! select the first entry of octave zero. For a live reset retain the address
//! latch as in A7800 and clear timer/IRQ state as specified here (U-1857).
//! [3][5] single-source (A7800 reset image), single-source (MAME comparison).
//!
//! ## 2. Phase, keyboard pitch and detune
//!
//! Use phase in units of 1/65536 of a sine step, wrapping after 1024 steps.
//! Let subnote `x = 64 * (KC - (KC >> 2)) + KF + coarse + vibrato`.
//! The four gaps in the 16-note code are $3, $7, $B and $F. Each aliases the
//! next semitone for this arithmetic, including a carry from $F to the next
//! octave. The zero point is the lowest KC of octave zero (C-sharp in Yamaha
//! note naming). DT2 values 0–3 give coarse offsets 0, 384, 500, 608 in
//! units of 1/64 semitone, from 0, 600, 781, 950 cents rounded to the nearest
//! subnote. Clamp x into 0..6143. Split it into octave `o = x / 768` and
//! within-octave subnote `j = x % 768`. [1][3][5] official (period
//! document) for DT2 and single-source (A7800) for clamping and invalid codes.
//!
//! The reference-octave step `F(j)` is a hardware approximation to an
//! exponential. The following 16-subnote interpolation generates all 768
//! measured values in A7800. For segment `s = j / 16`, use anchor B and
//! parameter S from the rows below. The low nibble of j selects weights.
//!
//! ```text
//! s       0    1    2    3    4    5    6    7    8    9    10   11
//! B    1299 1318 1337 1356 1376 1396 1416 1437 1458 1479 1501 1523
//! S      19   19   19   20   20   20   21   20   21   21   22   22
//! s      12   13   14   15   16   17   18   19   20   21   22   23
//! B    1545 1567 1590 1613 1637 1660 1685 1709 1734 1759 1785 1811
//! S      22   22   23   23   23   24   24   24   25   25   26   26
//! s      24   25   26   27   28   29   30   31   32   33   34   35
//! B    1837 1864 1891 1918 1946 1975 2003 2032 2062 2092 2122 2153
//! S      26   27   27   28   28   28   29   30   30   30   31   31
//! s      36   37   38   39   40   41   42   43   44   45   46   47
//! B    2185 2216 2249 2281 2315 2348 2382 2417 2452 2488 2524 2561
//! S      31   31   31   31   31   31   30   30   30   30   30   30
//! ```
//!
//! Sum the weights for set bits 0–3. Through segment 36 the weights are
//! `[S >> 3, S >> 2, S >> 1, S]`. From segment 37 use
//! `[(S | 1) / 8 + 2, 8, (S | 1) / 2, (S | 1) + 1]` with integer
//! divisions. In this latter region add four to the sum when S is even and
//! both bits 2 and 3 are set. F is B plus half the sum rounded down.
//! [3][4][7] hw-measured (A7800 phase steps), consensus (integer
//! interpolation reproduces all 768 values).
//!
//! In phase units the base is `64 * ((F(j) << o) >> 2)`. For DT1 form
//! `k = min(KC >> 2, 28)`, using KC before DT2 and PM. Magnitude is zero
//! if `d = DT1 & 3` is zero. Otherwise set
//! `h = (k >> 2) + [0, 9, 11, 12][d]` and select element
//! `4 * (h & 1) + (k & 3)`
//! from `[16, 17, 19, 20, 22, 24, 27, 29]`, then shift that value right by
//! `9 - (h >> 1)`. The term in phase units is this magnitude times 64,
//! negated when DT1 bit 2 is set. Add it to the base, then multiply by MUL
//! (MUL zero divides by two). Shifts discard low bits. Advance phase after
//! synthesis, wrapping the phase and masking the sine index to 10 bits.
//! Nuked-OPM computes DT1 from a modulated key code. The XM profile uses
//! the original KC and A7800's octave saturation. [3][5][7] consensus
//! (detune magnitude rule), single-source (A7800 application order).
//!
//! ## 3. Envelope and key sources
//!
//! Envelope attenuation E ranges from 0 (loud) to 1023. A shared divider
//! advances a shared tick counter G on every third frame, starting at G=1
//! on frame three. For each operator, let `ksr = KC >> (5 - KS)`.
//! AR, D1R and D2R of zero give a permanently zero increment. Otherwise
//! their effective rates are `2 * field + ksr`. Release uses
//! `4 * RR + 2 + ksr` even for RR=0. Cap the effective rate r at 63.
//! [3][5] consensus (key scaling and divider), single-source (A7800
//! increment sequence below).
//!
//! Decompose r into `q = r >> 2` and `f = r & 3`. The update shift is
//! `t = max(11 - q, 0)`. Tick only when G is divisible by `2^t` and
//! use `i = (G >> t) & 7`. For q<12 the increment is bit i of mask
//! `[0xAA, 0xBA, 0xEE, 0xFE][f]`. For q=12..14 it is
//! `2^(q-12) * (1 + bit_i([0x00, 0x88, 0xAA, 0xEE][f]))`.
//! For q=15 it is 8, except Attack r=62..63 uses 16.
//!
//! - **Attack** subtracts `ceil((E + 1) * increment / 16)`. Clamp at
//!   zero and enter Decay on reaching zero.
//! - **Decay** adds the increment and then enters Sustain when E reaches
//!   or exceeds D1L. The threshold is `32 * D1L` except code 15 gives
//!   `32 * 31`. The comparison happens on a qualified tick even for
//!   increment zero. A zero rate uses shift zero for this check.
//! - **Sustain** adds the D2R increment. **Release** adds the RR increment.
//!   Either enters Off and clamps E to 1023 at the upper limit.
//! - **Off** leaves E at its silent value.
//!
//! The manual key source is written as a whole four-bit mask for one channel.
//! Each operator sees the logical OR of its manual and CSM keys. A rising
//! edge resets phase to zero, enters Attack from the current attenuation,
//! and immediately applies one attack update using index i at the current
//! G, even if G fails the cadence test. A falling edge from Attack, Decay
//! or Sustain enters Release without a phase reset. A write that preserves
//! the effective key level causes no edge. Envelope parameter writes affect
//! later updates. [3][5][7] single-source (A7800 for immediate attack,
//! decay transition and tick rules), consensus (key-source combination).
//!
//! ## 4. Log-sine, volume and feedback
//!
//! Derive the A7800 log-sine and exponential tables offline. The equations
//! define mathematical reals, then quantize to integer constants. Runtime
//! synthesis only uses integer operations. For phase index `i = 0..1023`
//! the attenuation is `floor(-256 * log2(abs(sin((2*i+1)*pi/1024))) + 1/2)`.
//! Phase bit 9 gives a negative sign. This half-bin sine grid never samples
//! zero. The effective envelope `e = E + 8*TL + AM` reaches the logarithmic
//! sum as `a = 4*e + sine_attenuation`. With octave shift `a / 256`
//! and fine index `z = a % 256`, the positive base is
//! `4 * floor((floor(65536 * 2^(-(z+1)/256)) + 16) / 32)`.
//! Shift the base by the octave shift and then apply the sign. Return zero
//! for `a >= 13*256`. For example, at zero attenuation, sine index 0 gives
//! log attenuation 2137, and sine index 255 gives zero and output 8168.
//! [3][4][5][7] hw-measured (sine grid and attenuation) and single-source
//! (A7800 output quantization and sign).
//!
//! For M1, feedback zero adds no phase offset. Otherwise, add
//! `(M1[n-1] + M1[n-2]) >> (10 - feedback)` sine steps to its current
//! integer phase. A signed right shift rounds toward negative infinity.
//! Every other operator adds `modulation_sum >> 1` sine steps to its own
//! integer phase. Shift after summing. Mask the result to 10 bits. Feedback
//! and MEM save signed linear values, before stereo gating.
//! [3] single-source (A7800 signal ages and arithmetic).
//!
//! ## 5. Operator routing and the MEM delay
//!
//! The new M1 sample updates feedback history immediately, but the routing
//! matrix sees the previous M1 sample A. Each channel has one signed MEM
//! latch D, read before evaluating the channel and updated afterward.
//! The table gives the modulation inputs for the three remaining operators,
//! which may be evaluated in column order. B is current M2, C is current C1
//! and F is current C2. A zero input means an unmodulated sine.
//!
//! ```text
//! ALG   M2 input   C1 input   C2 input   Next MEM   Channel output
//!  0       D          A          B          C             F
//!  1       D          0          B         A+C            F
//!  2       D          0         A+B         C             F
//!  3       0          A         D+B         C             F
//!  4       0          A          B          D            C+F
//!  5       D          A          A          A           B+C+F
//!  6       0          A          0          D           B+C+F
//!  7       0          0          0          D          A+B+C+F
//! ```
//!
//! Algorithm changes keep both the feedback history and MEM latch, even
//! across an algorithm that does not read MEM. [1][3][5][7] official
//! (period routing charts), single-source (A7800 sample delays). The
//! sample-level ymfm topology evaluates freshly generated operator outputs
//! through the algorithm and does not model this A7800 MEM delay.
//!
//! ## 6. Low-frequency oscillator
//!
//! Maintain an 8-bit phase i and a 4-bit residue, with a frame counter.
//! Increment the frame counter each frame. When it reaches
//! `2^(18 - exponent)`, subtract that interval once and add
//! `16 + fraction` to the residue. Add the carry above bit 3 to the phase
//! modulo 256 and retain the low four residue bits. Writing $18 changes the
//! interval and residue increment while preserving those accumulators. While
//! $01 D1 is set, hold phase at zero and freeze the two accumulators.
//! The AM and PM output still follow waveform position zero. [3][4][5]
//! hw-measured (phase hold) and single-source (A7800 divider behavior).
//!
//! The waveform produces raw unsigned amplitude a and signed pitch p.
//! Split ranges at 128 unless shown otherwise.
//!
//! ```text
//! Waveform   a (i<128 / i>=128)        p
//! Saw        255-i                     i / i-255
//! Square     255 / 0                   +128 / -128
//! Triangle   255-2*i / 2*i-256         2*i, 255-2*i, 256-2*i, 2*i-511
//!                                      in successive 64-position quarters
//! Noise      held noise byte           a-128
//! ```
//!
//! Scale each by its own depth using signed division toward zero,
//! `lfa = a * AMD / 128` and `lfp = p * PMD / 128`. Only AM-enabled
//! operators receive AM, which is zero for AMS=0 and otherwise
//! `lfa << (AMS - 1)`. Vibrato in phase-note units is zero for PMS=0,
//! `lfp >> (6-PMS)` for PMS=1..5, or `lfp << (PMS-5)` for PMS=6..7.
//! ymfm uses arithmetic shifts for depth scaling and has different endpoint
//! codes for some shapes. The XM profile uses the expressions above.
//! [3][5] hw-measured (A7800 periodic waveform evidence), single-source
//! (A7800 depth arithmetic).
//!
//! For noise LFO use a second clock domain within the frame model: maintain
//! a 25-bit history H initialized to 1 and shift left twice per frame.
//! After each shift, set bit 0 to `1 XOR bit17(H) XOR bit14(H)` using the
//! shifted word. Discard bits above bit 24. After advancing the LFO phase, make
//! `H[24:17]` available to the *next* phase index, `(i+1) mod 256`.
//! The current phase reads its previously stored byte. Initialize the 256
//! byte positions to zero. This also defines rate changes that skip an
//! index and clocking while another waveform is selected. Maintain this
//! separate history even when audio noise is disabled. Start it at the same
//! seed on chip reset for the XM frame model (U-1856). A7800 instead uses a
//! repeated capture excerpt whose period it explicitly reports as unphysical.
//! For this one unmodeled physical waveform the XM profile takes the
//! generative MAME/ymfm noise source and A7800's depth and PM convention.
//! U-1856 tracks sampling age, AM/PM polarity and actual sequence.
//! [3][5] single-source (MAME running noise source), unknown (exact
//! silicon sequence).
//!
//! ## 7. Channel-7 noise
//!
//! The audio noise runs continuously. Maintain a 16-bit phase residue and a
//! 17-bit register R, both initially zero. After output each frame add
//! `64 * floor(2048 / (32 - min(N, 30)))` to the phase residue. Each
//! carry past bit 15 shifts R one place right and inserts
//! `1 XOR bit0(R) XOR bit3(R)` in bit 16. Keep the low 16 residue bits.
//! N=30 and N=31 have the same rate. When enabled in register $0F, C2 of
//! channel 7 ignores its incoming modulation and returns magnitude
//! `2 * max(1023-e, 0)`, positive for R bit 16 set and negative otherwise.
//! Its envelope, phase and pan otherwise remain live. ymfm clocks its LFSR
//! continuously at two steps per frame, then holds a sampled bit. The XM
//! audio-noise profile instead uses A7800's variable shift clock and zero
//! seed. U-1856 tracks the divider and reset phase on hardware.
//! [3][5] single-source (A7800 audio-noise stepping and amplitude).
//!
//! ## 8. Timers, status and CSM
//!
//! Timer A period is `64 * (1024 - A)` master clocks. Timer B period is
//! `1024 * (256 - B)`. A run-bit rising edge loads the current period.
//! Holding the bit set preserves the running deadline. Clearing it stops
//! the timer. Reload register writes affect the next reload. At overflow
//! immediately schedule the next period, and set the corresponding sticky
//! status bit only if the flag-enable bit was set at that overflow.
//! Clearing a flag-enable bit or stopping a timer preserves its sticky bit.
//! A $14 flag-clear strobe clears the matching bit, independently for A
//! and B. MAME shortens the first Timer B interval according to the phase
//! of its free-running divider. A7800 starts the full interval (U-1857).
//! IRQ is asserted while either flag is set, so clearing one of two
//! flags leaves the pin asserted (low). [1][3][5] official (timer functions),
//! consensus (periods), single-source (A7800 for start phase and IRQ rules).
//!
//! With CSM enabled, every Timer A overflow posts a key-on request
//! independently of Timer A flag enable. At the end of the next synthesis
//! step, set the CSM key source for all 32 operators. Clear that source at
//! the end of the following step unless another overflow has posted a new
//! key-on request. With A=1023, successive overflow requests can keep CSM
//! keyed without a falling edge. A manual key that remains high prevents
//! CSM retriggering that operator. Disabling CSM affects new overflow
//! requests and allows a pending pulse to complete. [3][4][5]
//! hw-measured (CSM ordering) and single-source (A7800 request latch).
//!
//! ## 9. DAC interface and diagnostic controls
//!
//! Sum each side's enabled channel outputs in a wide signed accumulator,
//! then saturate each side to -32768..32767. That signed PCM pair is the XM
//! reference output. A7800 combines the two completed streams in the board's
//! mono mixer and omits the physical DAC round trip. MAME includes it.
//! [2][3][5] single-source (A7800 output contract).
//!
//! On the actual pins, SO sends right then left in 16 two-master-clock bit
//! times each. Each word has three unused bits followed by mantissa D0–D9
//! then exponent S0–S2, each LSB first. The external YM3012 holds the
//! two converted values separately using SH1/SH2. The serialized data is one
//! frame behind the measured internal operator slots. Exponent zero is
//! invalid. The mantissa is offset binary. For a digital word with unsigned
//! mantissa m and exponent s, the signed integer DAC equivalent is
//! `(m - 512) * 2^(s-1)`, excluding the physical half-quantum bias and
//! analog filtering. To encode a signed sum, clamp first, choose the
//! smallest right shift k in 0..6 for which the shifted sum fits
//! -512..511, then set `m = (sum >> k) + 512` and `s = k + 1`.
//! The lower bits discarded by the arithmetic shift are DAC precision loss.
//! U-1858 tracks pin and overload verification. [4][5][6] official
//! (period DAC document), hw-measured (serial order and timing), and
//! single-source (MAME integer conversion). The legacy measurement notes
//! express scale with an inverse exponent. Use the ymfm wire-code polarity
//! above for the optional digital conversion (U-1858).
//!
//! Test register D1 holds LFO phase as above. The XM profile ignores the
//! other bits. Measurements report D6 enables internal diagnostic data on
//! status, D7 selects its upper byte, D5 halts the envelope, D4 negates
//! output, and D3 affects phase and AM. D2 has LFO/timer effects and D0
//! changes internal timing. They are outside the sample model (U-1855).
//! Writing $1B updates CT1/CT2 independently of waveform selection.
//! [1][3][4][5] hw-measured (diagnostic functions), single-source
//! (A7800 test-bit subset), consensus (CT writes).
//!
//! # Known unknowns
//!
//! - U-1854 — CPU bus BUSY duration, read drive and busy-write acceptance.
//! - U-1855 — Diagnostic register timing and internal data readback.
//! - U-1856 — Reset alignment and latch timing of audio and LFO noise.
//! - U-1857 — Timer and CSM ordering against chip slots and reset.
//! - U-1858 — Physical stereo serial overload codes and XM analog output.
//! - U-1859 — Extreme KC/KF, detune and PM arithmetic on silicon.
//!
//! # References
//!
//! 1. Yamaha, [YM2151 catalog LSI-2121512, Dec. 1991](https://bitsavers.org/components/yamaha/YM2151_199112.pdf),
//!    pp. 1–5, and [YM2151 OPM Application Manual](https://map.grauw.nl/resources/sound/yamaha_ym2151_synthesis.pdf),
//!    register descriptions, operator connection charts and detune section
//!    (printed p. 22). Period documents.
//! 2. [A7800 v5.2](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/bus/a7800/xm.cpp),
//!    `src/devices/bus/a7800/xm.cpp:5–21,57–58,92–112,185–211`.
//! 3. [A7800 v5.2, Burczynski and Corvi OPM model](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/sound/ym2151.cpp),
//!    `src/devices/sound/ym2151.cpp:10–237,240–449,452–909,919–937,
//!    1033–1180,1391–1653,1661–1864`.
//! 4. [Jarek Burczynski, YM2151 measurement notes, at A7800 v5.2](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/sound/ym2151.txt),
//!    `src/devices/sound/ym2151.txt:6–45,49–156`, and the hardware
//!    observations recorded in reference 3 at lines 165–188, 311–329,
//!    1495–1497 and 1618–1625.
//! 5. [MAME with ymfm, 492ba87b](https://github.com/mamedev/mame/tree/492ba87b59b1c76884736f05c209c36cf4d59270/3rdparty/ymfm/src),
//!    `3rdparty/ymfm/src/ymfm_opm.h:49–118,174–205`,
//!    `ymfm_opm.cpp:48–93,173–245,266–343,416–535`,
//!    `ymfm_fm.ipp:39–112,171–322,472–491,961–1086,1473–1593`, and
//!    `ymfm.h:150–249`. Legacy phase observations shared with A7800
//!    count as one source.
//! 6. Yamaha, [YM3012 catalog LSI-2130123, Apr. 1992](https://bitsavers.org/components/yamaha/YM3012_199204.pdf),
//!    pp. 1, 3–5. Period document.
//! 7. [Nuked-OPM, f209e6ed](https://github.com/nukeykt/Nuked-OPM/blob/f209e6ed3712032b641d53ce8fb24824eae6adc3/opm.c),
//!    `opm.c:39–117,119–193,196–230,239–280,282–470,502–529`.
//! 8. [js7800, 2c1b9146](https://github.com/raz0red/js7800/blob/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe/src/js/prosystem/Xm.js),
//!    `src/js/prosystem/Xm.js:91–121,153–171` (XM comparison).
//! 9. [MAME XM driver, 492ba87b](https://github.com/mamedev/mame/blob/492ba87b59b1c76884736f05c209c36cf4d59270/src/devices/bus/a7800/xboard.cpp),
//!    `src/devices/bus/a7800/xboard.cpp:119–129,203–230`.
//! 10. [MSX Wiki, Yamaha SFG-01](https://msx.org/wiki/Yamaha_SFG-01), hardware
//!     description of the OPM/YM3012 pair.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod envelope;
mod synthesis;
mod tables;

use envelope::{Operator, Stage};
use top_state::{StateError, pod_struct};

/// Input clocks per stereo sample in the XM profile.
pub const CLOCKS_PER_FRAME: u32 = 64;

/// Persistent digital state of one YM2151.
///
/// The field-tagged snapshot uses the same codec as the other FM chips.
/// The containing machine owns the chunk identity and its input-clock conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ym2151 {
    registers: [u8; 256],
    channels: [Channel; 8],
    lfo: Lfo,
    timers: [u32; 2],
    noise_history: u32,
    noise_fraction: u16,
    envelope_tick: u32,
    envelope_divider: u8,
    frame_clocks: u8,
    address: u8,
    status: u8,
    csm_pending: bool,
    csm_key: bool,
}

pod_struct!(Ym2151 {
    1 => registers: [u8; 256],
    2 => channels: [Channel; 8],
    3 => lfo: Lfo,
    4 => timers: [u32; 2],
    5 => noise_history: u32,
    6 => noise_fraction: u16,
    7 => envelope_tick: u32,
    8 => envelope_divider: u8,
    9 => frame_clocks: u8,
    10 => address: u8,
    11 => status: u8,
    12 => csm_pending: bool,
    13 => csm_key: bool,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Channel {
    operators: [Operator; 4],
    feedback: [i32; 2],
    memory: i32,
}

pod_struct!(Channel {
    1 => operators: [Operator; 4],
    2 => feedback: [i32; 2],
    3 => memory: i32,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Lfo {
    frames: u32,
    fraction: u8,
    phase: u8,
    am_depth: u8,
    pm_depth: u8,
    am: u16,
    pm: i16,
    noise_history: u32,
    noise_wave: [u8; 256],
}

pod_struct!(Lfo {
    1 => frames: u32,
    2 => fraction: u8,
    3 => phase: u8,
    4 => am_depth: u8,
    5 => pm_depth: u8,
    6 => am: u16,
    7 => pm: i16,
    8 => noise_history: u32,
    9 => noise_wave: [u8; 256],
});

impl Default for Ym2151 {
    fn default() -> Self {
        Self {
            registers: [0; 256],
            channels: [Channel {
                operators: [Operator::default(); 4],
                feedback: [0; 2],
                memory: 0,
            }; 8],
            lfo: Lfo {
                frames: 0,
                fraction: 0,
                phase: 0,
                am_depth: 0,
                pm_depth: 0,
                am: 0,
                pm: 0,
                noise_history: 1,
                noise_wave: [0; 256],
            },
            timers: [0; 2],
            noise_history: 0,
            noise_fraction: 0,
            envelope_tick: 0,
            envelope_divider: 0,
            frame_clocks: 0,
            address: 0,
            status: 0,
            csm_pending: false,
            csm_key: false,
        }
    }
}

impl Ym2151 {
    /// Install the live reset image, retaining the selected register address.
    pub fn reset(&mut self) {
        *self = Self {
            address: self.address,
            ..Self::default()
        };
    }

    /// Read either bus port, selected by bit zero of `port`.
    #[must_use]
    pub const fn read(&self, port: u8) -> u8 {
        if port & 1 == 0 { 0xff } else { self.status }
    }

    /// Whether the active-low IRQ pin is asserted.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.status != 0
    }

    /// Levels of CT1 and CT2, with CT1 in bit zero.
    #[must_use]
    pub const fn ct(&self) -> u8 {
        self.registers[0x1b] >> 6
    }

    /// Transfer a byte at the current clock. Advance through the transfer
    /// timestamp before calling this method.
    pub fn write(&mut self, port: u8, data: u8) {
        if port & 1 == 0 {
            self.address = data;
            return;
        }
        let register = usize::from(self.address);
        match register {
            0x01 => {
                self.registers[register] = data & 2;
                if data & 2 != 0 {
                    self.lfo.phase = 0;
                }
            }
            0x08 => {
                let channel = usize::from(data & 7);
                let kc = self.registers[0x28 + channel] & 127;
                for (slot, bit) in [3, 5, 4, 6].into_iter().enumerate() {
                    let ar = self.registers[0x80 + slot * 8 + channel];
                    self.channels[channel].operators[slot].set_keys(
                        data & (1 << bit) != 0,
                        self.csm_key,
                        kc,
                        ar,
                        self.envelope_tick,
                    );
                }
            }
            0x14 => self.write_timer_control(data),
            0x19 => {
                if data & 0x80 == 0 {
                    self.lfo.am_depth = data & 127;
                } else {
                    self.lfo.pm_depth = data & 127;
                }
            }
            0x0f | 0xa0..=0xbf => self.registers[register] = data & 0x9f,
            0x11 => self.registers[register] = data & 3,
            0x1b => self.registers[register] = data & 0xc3,
            0x28..=0x2f | 0x40..=0x7f => self.registers[register] = data & 0x7f,
            0x30..=0x37 => self.registers[register] = data & 0xfc,
            0x38..=0x3f => self.registers[register] = data & 0x73,
            0x80..=0x9f | 0xc0..=0xdf => self.registers[register] = data & 0xdf,
            0x10 | 0x12 | 0x18 | 0x20..=0x27 | 0xe0..=0xff => {
                self.registers[register] = data;
            }
            _ => {}
        }
    }

    fn timer_period(&self, timer: usize) -> u32 {
        if timer == 0 {
            let reload = u32::from(self.registers[0x10]) * 4 + u32::from(self.registers[0x11] & 3);
            CLOCKS_PER_FRAME * (1024 - reload)
        } else {
            1024 * (256 - u32::from(self.registers[0x12]))
        }
    }

    fn write_timer_control(&mut self, data: u8) {
        let previous = self.registers[0x14];
        self.registers[0x14] = data & 0x8f;
        self.status &= !((data >> 4) & 3);
        for timer in 0..2 {
            let run = 1 << timer;
            if data & run == 0 {
                self.timers[timer] = 0;
            } else if previous & run == 0 {
                self.timers[timer] = self.timer_period(timer);
            }
        }
    }

    /// Advance by input clocks, emitting each completed frame as [left, right].
    pub fn advance(&mut self, clocks: u64, mut output: impl FnMut([i16; 2])) {
        self.advance_frames::<false>(clocks, 0, |sample, _| output(sample));
    }

    /// Emit the canonical frame and an optional channel-masked listening frame.
    /// The mask affects only the second output; all operators keep running.
    pub fn advance_with_listening(
        &mut self,
        clocks: u64,
        enabled: u8,
        output: impl FnMut([i16; 2], [i16; 2]),
    ) {
        self.advance_frames::<true>(clocks, enabled, output);
    }

    fn advance_frames<const LISTENING: bool>(
        &mut self,
        mut clocks: u64,
        enabled: u8,
        mut output: impl FnMut([i16; 2], [i16; 2]),
    ) {
        while clocks != 0 {
            let frame = CLOCKS_PER_FRAME - u32::from(self.frame_clocks);
            let mut step = frame.min(u32::try_from(clocks).unwrap_or(u32::MAX));
            for remaining in self.timers {
                if remaining != 0 {
                    step = step.min(remaining);
                }
            }
            clocks -= u64::from(step);
            for timer in 0..2 {
                let remaining = self.timers[timer];
                if remaining == step {
                    self.timers[timer] = self.timer_period(timer);
                    let control = self.registers[0x14];
                    self.status |= (control >> 2) & (1 << timer);
                    self.csm_pending |= timer == 0 && control & 0x80 != 0;
                } else {
                    self.timers[timer] = remaining.saturating_sub(step);
                }
            }
            if step == frame {
                self.frame_clocks = 0;
                let (canonical, listening) = self.synthesize::<LISTENING>(enabled);
                output(canonical, listening);
            } else {
                self.frame_clocks += step.to_le_bytes()[0];
            }
        }
    }

    /// Decode and validate a snapshot before replacing the current chip.
    ///
    /// # Errors
    ///
    /// Returns an error for an incomplete stream or invalid chip state.
    pub fn restore(&mut self, input: &mut impl top_state::Get) -> Result<(), StateError> {
        use top_state::Pod;

        let mut next = Self::default();
        next.get_file(input)?;
        if !next.valid() {
            return Err(StateError::InvalidScalar);
        }
        *self = next;
        Ok(())
    }

    /// Inspect the stored register image without changing the address latch.
    #[must_use]
    pub const fn registers(&self) -> &[u8; 256] {
        &self.registers
    }

    /// Current timer countdowns and per-channel operator key states.
    /// Operators are in M1, M2, C1, C2 register order.
    #[must_use]
    pub fn debug_status(&self) -> ([u32; 2], [[bool; 4]; 8]) {
        (
            self.timers,
            self.channels
                .map(|channel| channel.operators.map(|op| op.manual || self.csm_key)),
        )
    }

    /// Number of input edges since the last stereo frame.
    #[must_use]
    pub const fn frame_phase(&self) -> u8 {
        self.frame_clocks
    }

    /// Check the internal invariants of a decoded chip snapshot.
    #[must_use]
    pub fn valid(&self) -> bool {
        let control = self.registers[0x14];
        self.frame_clocks < 64
            && self.envelope_divider < 3
            && self.status < 4
            && self.timers[0] <= 65_536
            && self.timers[1] <= 262_144
            && (self.timers[0] != 0) == (control & 1 != 0)
            && (self.timers[1] != 0) == (control & 2 != 0)
            && self.noise_history < 1 << 17
            && self.lfo.valid()
            && self.channels.iter().all(Channel::valid)
    }
}

impl Lfo {
    fn valid(&self) -> bool {
        self.frames < 1 << 18
            && self.fraction < 16
            && self.am_depth < 128
            && self.pm_depth < 128
            && self.am <= 253
            && (-127..=127).contains(&self.pm)
            && self.noise_history < 1 << 25
    }
}

impl Channel {
    fn valid(&self) -> bool {
        (-16_336..=16_336).contains(&self.memory)
            && self
                .feedback
                .iter()
                .all(|value| (-8168..=8168).contains(value))
            && self.operators.iter().all(|op| {
                op.phase < 1 << 26
                    && op.level <= 1023
                    && (op.stage != Stage::Off || op.level == 1023)
            })
    }
}

/// Encode a clipped PCM level as a YM3012 word. The three unused low bits
/// are zero, followed by the 10-bit mantissa and three-bit exponent.
#[must_use]
pub fn dac_word(sample: i16) -> u16 {
    let mut mantissa = sample;
    let mut exponent = 1_u16;
    while !(-512..=511).contains(&mantissa) {
        mantissa >>= 1;
        exponent += 1;
    }
    (u16::from_ne_bytes((mantissa + 512).to_ne_bytes()) << 3) | (exponent << 13)
}

#[cfg(test)]
mod tests;
