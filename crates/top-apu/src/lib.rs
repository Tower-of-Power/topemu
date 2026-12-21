// SPDX-License-Identifier: MPL-2.0
//! Ricoh RP2A03 / RP2A07 / Dendy UA6527P — NES / Famicom audio processing unit.
//!
//! # Used in
//!
//! Integrated on the same NMOS silicon die as the 6502-derived CPU in every
//! NES / Famicom family console \[1]\[2]\[3]:
//!
//! - **Famicom (`HVC-001`)** and **AV Famicom (`HVC-101`)**: NTSC `RP2A03`
//!   (early revisionless 1983 units, `RP2A03E`, `RP2A03G`, `RP2A03H`). Pairs
//!   with the **Famicom Disk System (`HVC-022`)** RAM adapter, which routes
//!   expansion audio back through cartridge pins 45/46 (§9).
//! - **NES front-loader (`NES-001`, NTSC-U)** and **NES top-loader (`NES-101`)**:
//!   NTSC `RP2A03G` and `RP2A03H` (stock consoles omit cartridge expansion
//!   audio routing, §9).
//! - **PAL NES (`NES-001`, PAL-A / PAL-B)**: PAL `RP2A07` and `RP2A07A`
//!   (master ÷16 CPU divider, PAL noise/DMC/frame-counter tables).
//! - **Dendy / PAL famiclones**: UMC `UA6527P` (and single-chip `UM6561`
//!   derivatives) running on the PAL 6× colourburst crystal with a master ÷15
//!   CPU divider and NTSC APU lookup tables (§7, [U-1135]).
//! - **Nintendo Vs. System**: `RP2A03` / `RP2A03E` / `RP2A03G` (single or
//!   dual-system boards; dual-system mixing is board-owned in `S-NES-SYS`).
//!
//! # Overview
//!
//! The APU combines five digital sound generators, a programmable frame
//! counter (sequencer), and two on-die non-linear resistor-ladder DAC outputs
//! (`consensus` \[1]\[2]\[3]):
//!
//! - **Pulse 1 (`$4000–$4003`) & Pulse 2 (`$4004–$4007`)**: variable-duty
//!   square generators with volume envelopes, length counters, and automatic
//!   period sweep units (differing in negate-mode carry-in, §1).
//! - **Triangle (`$4008–$400B`)**: 32-step quantized triangle generator with a
//!   length counter and 7-bit linear counter (§2).
//! - **Noise (`$400C–$400F`)**: 15-bit LFSR pseudo-random noise generator with
//!   long/short feedback modes, volume envelope, and length counter (§3).
//! - **DMC (`$4010–$4013`)**: 7-bit delta modulation channel with direct DAC
//!   load, automatic 1-bit DPCM playback, and bus-mastering DMA sample fetches
//!   arbitrated with `S-NES-SYS` (§4).
//! - **Status (`$4015`) & Frame Counter (`$4017`)**: channel enable/status
//!   flags, IRQ flags, and 4-step / 5-step quarter- and half-frame clocking
//!   (§4–§6).
//!
//! **Clock source, dividers, and half-master tick grid.** M-NES runs on an
//! exact **half-master tick grid** (`2 × f_master`) so that even Dendy's odd
//! ÷15 CPU divider splits cleanly into integer φ1/φ2 half-cycles (`15` ticks
//! per half-cycle). The APU clock is `f_CPU / 2` across all regions
//! (`consensus` \[1]\[2]\[3]\[6]):
//!
//! ```text
//! Quantity                     NTSC (RP2A03)              PAL (RP2A07)          Dendy (UA6527P)
//! Master crystal (f_master)    236,250,000 / 11 Hz        53,203,425 / 2 Hz     53,203,425 / 2 Hz
//!                              (~21,477,272.73 Hz)        (26,601,712.5 Hz)     (26,601,712.5 Hz)
//! Half-master tick grid        472,500,000 / 11 Hz        53,203,425 Hz         53,203,425 Hz
//!                              (~42,954,545.45 Hz)        (exact integer)       (exact integer)
//! CPU clock (f_CPU)            f_master / 12              f_master / 16         f_master / 15
//!                              (~1,789,772.73 Hz)         (1,662,607.03125 Hz)  (1,773,447.5 Hz)
//! APU clock (f_APU = f_CPU/2)  f_master / 24              f_master / 32         f_master / 30
//!                              (~894,886.36 Hz)           (831,303.515625 Hz)   (886,723.75 Hz)
//! Half-master ticks / CPU cyc  24 (12 + 12)               32 (16 + 16)          30 (15 + 15)
//! Half-master ticks / APU cyc  48                         64                    60
//! Half-master ticks / PPU dot  8 (f_master / 4)           10 (f_master / 5)     10 (f_master / 5)
//! Canonical 48 kHz period      39,375 / 44 ticks          709,379 / 640 ticks   709,379 / 640 ticks
//!                              (13,125 / 352 CPU cyc)     (709,379 / 20,480)    (709,379 / 19,200)
//! ```
//!
//! Note: Mesen2 rounds CPU clock rates to integer Hz (`1,789,773`, `1,662,607`,
//! `1,773,448`) for audio resampling \[1] (`Core/NES/NesConstants.h:9-11`),
//! while ares uses exact 6× NTSC/PAL colourburst doubles \[2]
//! (`ares/fc/system/system.cpp:52-74`). Tower of Power uses the exact rational
//! crystal rates above in integer arithmetic (`ADR-0002` \[7]).
//!
//! **Outputs and canonical 48 kHz boundary.** Physically, the 2A03/2A07 drives
//! two separate analog audio pins: **Pin 1** sums Pulse 1 + Pulse 2 (`0..=30`)
//! through a non-linear DAC, and **Pin 2** sums Triangle (`0..=15`), Noise
//! (`0..=15`), and DMC (`0..=127`) through a second non-linear DAC, which the
//! motherboard combines into mono audio alongside any expansion-audio loop
//! (`consensus` \[1]\[2]\[3]). `top-apu` is `#![no_std]`, `#![forbid(unsafe_code)]`,
//! and `#![deny(clippy::float_arithmetic)]` with zero wall-clock or RNG
//! dependencies: it produces exact digital channel outputs (`u8`), DMA/IRQ
//! signals, and piecewise-constant integer spans for `top-audio`, which owns
//! the deterministic integer non-linear DAC, rate conversion to canonical
//! **48,000 Hz signed 16-bit stereo**, and serialized mixer history
//! (`ADR-0005 §4` \[7], §8).
//!
//! **Evidence tags** follow `docs/process/CLEAN-ROOM.md`: `hw-measured`,
//! `official`, `consensus` (≥ 2 independent accurate sources agree),
//! `single-source (Mesen2)` (M-NES reference authority at commit `b9fa69dd`
//! decides divergences), and `unknown` (`U-1130..U-1136`).
//!
//! # Register / port map
//!
//! APU registers occupy `$4000–$4013`, `$4015`, and `$4017` (write). All
//! write-only APU addresses (`$4000–$4013`) return external open bus on read
//! (`S-NES-SYS`). `$4014` (OAM DMA), `$4016` (controller strobe/port 1), and
//! `$4017` read (controller port 2) are owned by `S-NES-SYS`. Register layout
//! is `consensus` \[1]\[2]\[3].
//!
//! ```text
//! Addr    Acc  Unit     Bit fields (MSB .. LSB)
//! $4000   W    Pulse 1  7..6:duty  5:len halt/env loop  4:const vol  3..0:vol/env period
//! $4001   W    Pulse 1  7:sweep en  6..4:sweep period(P)  3:negate  2..0:shift(S)
//! $4002   W    Pulse 1  7..0:timer period low [7:0]
//! $4003   W    Pulse 1  7..3:length index  2..0:timer period high [10:8] (resets phase & env)
//! $4004   W    Pulse 2  7..6:duty  5:len halt/env loop  4:const vol  3..0:vol/env period
//! $4005   W    Pulse 2  7:sweep en  6..4:sweep period(P)  3:negate  2..0:shift(S)
//! $4006   W    Pulse 2  7..0:timer period low [7:0]
//! $4007   W    Pulse 2  7..3:length index  2..0:timer period high [10:8] (resets phase & env)
//! $4008   W    Triangle 7:control / len halt  6..0:linear counter reload [6:0]
//! $4009   —    Unused   Writes ignored
//! $400A   W    Triangle 7..0:timer period low [7:0]
//! $400B   W    Triangle 7..3:length index  2..0:timer period high [10:8] (sets linear reload)
//! $400C   W    Noise    7..6:-  5:len halt/env loop  4:const vol  3..0:vol/env period
//! $400D   —    Unused   Writes ignored
//! $400E   W    Noise    7:mode(1=short)  6..4:-  3..0:period index
//! $400F   W    Noise    7..3:length index  2..0:- (restarts env)
//! $4010   W    DMC      7:IRQ en  6:loop  5..4:-  3..0:rate index
//! $4011   W    DMC      7:-  6..0:direct load DAC level (0..127)
//! $4012   W    DMC      7..0:sample address ($C000 + A*64)
//! $4013   W    DMC      7..0:sample length (L*16 + 1 bytes)
//! $4015   W    Status   7..5:-  4:DMC en  3:Noise en  2:Tri en  1:P2 en  0:P1 en (clears DMC IRQ)
//! $4015   R    Status   7:DMC IRQ  6:Frame IRQ(clears)  5:internal open bus  4:DMC>0  3..0:N/T/P2/P1>0
//! $4017   W    Frame    7:mode(0=4-step,1=5-step)  6:IRQ inhibit  5..0:-
//! $4018*  R    Test     7..4:Pulse 2 out  3..0:Pulse 1 out (pin-30 test mode only; else open bus)
//! $4019*  R    Test     7..4:Noise out    3..0:Triangle out (pin-30 test mode only; else open bus)
//! $401A*  R    Test     7:-  6..0:DMC out (pin-30 test mode only; else open bus)
//! ```
//!
//! `*` `$4018–$401A` are only decoded when CPU pin 30 (test mode) is pulled
//! high on `RP2A03G`/`H` and `RP2A07`; on every retail console pin 30 is
//! grounded and `$4018–$401A` behave as unmapped cartridge space / open bus
//! (`single-source (Mesen2)` \[1] `Core/NES/APU/NesApu.cpp:91-110`, [U-1133]).
//!
//! # Behaviour and quirks
//!
//! ## 1. Pulse 1 and Pulse 2 (`$4000–$4007`)
//!
//! 1. **Duty sequences.** Each pulse channel selects one of four 8-step
//!    waveforms using bits `7..6` of `$4000` / `$4004`. On every timer expiry
//!    the 3-bit sequencer position decrements modulo 8 (`pos = (pos - 1) & 7`),
//!    so starting from step `0` visits indices `0, 7, 6, 5, 4, 3, 2, 1`
//!    (`consensus` \[1] `SquareChannel.h:15-20,102`, \[2] `pulse.cpp:5-10,16`,
//!    \[3]):
//!
//!    ```text
//!    Duty   Ratio              Table [0..=7]      Chronological output (0,7,6,5,4,3,2,1)
//!    00     12.5%              0 0 0 0 0 0 0 1    0 1 0 0 0 0 0 0
//!    01     25.0%              0 0 0 0 0 0 1 1    0 1 1 0 0 0 0 0
//!    10     50.0%              0 0 0 0 1 1 1 1    0 1 1 1 1 0 0 0
//!    11     25.0% negated      1 1 1 1 1 1 0 0    1 0 0 1 1 1 1 1
//!    ```
//!
//!    Certain famiclone `UA6527P` / `UM6561` dies swap bits `7` and `6`
//!    (exchanging `01` 25% and `10` 50% duties); this is modelled only when
//!    an explicit swapped-duty clone profile is selected (§7, [U-1135]).
//! 2. **Timer and prescaler.** The 11-bit period `t` (`$4002` / `$4006` low 8
//!    bits, `$4003` / `$4007` bits `2..0` high 3 bits) reloads an 11-bit down
//!    counter clocked every **APU cycle (2 CPU cycles)** (`consensus` \[1]
//!    `SquareChannel.h:76-80`, \[2] `pulse.cpp:14-17`, \[3]). Each duty step
//!    therefore lasts `2 * (t + 1)` CPU cycles, yielding fundamental frequency
//!    `f_CPU / (16 * (t + 1))`.
//! 3. **Sequencer phase reset on `$4003` / `$4007`.** Writing `$4003` or
//!    `$4007` immediately resets `duty_pos = 0` (the first step of the
//!    chronological sequence above), sets the envelope start flag (§5), and
//!    queues a length-counter load (§5), **without** resetting the 11-bit
//!    timer counter or the CPU/2 APU clock prescaler phase (`consensus` \[1]
//!    `SquareChannel.h:162-172`, \[2] `apu.cpp:144-152`, \[3]).
//! 4. **Sweep target period and one's- vs two's-complement negation.** The
//!    sweep unit (`$4001` / `$4005`: bit `7` enable `E`, bits `6..4` divider
//!    period `P`, bit `3` negate `N`, bits `2..0` shift `S`) computes a
//!    **continuous** target period from the live 11-bit period `t` regardless
//!    of `E` or `S` (`consensus` \[1] `SquareChannel.h:61-74`, \[2]
//!    `sweep.cpp:1-24`, \[3]):
//!    - Let `delta = t >> S`.
//!    - When `N == 0` (sweep down in pitch / period increases):
//!      `target = t + delta`.
//!    - When `N == 1` (sweep up in pitch / period decreases):
//!      - **Pulse 1 (`$4001`, one's-complement):** `target = t - delta - 1`
//!        (carry-in = `0`, adding bitwise `~delta`).
//!      - **Pulse 2 (`$4005`, two's-complement):** `target = t - delta`
//!        (carry-in = `1`, adding `~delta + 1 = -delta`).
//!    - If `target` would be negative when `N == 1` (e.g., `t = 0, S = 0` on
//!      Pulse 1), it does **not** trigger the `> $7FF` overflow mute condition.
//! 5. **Continuous muting condition.** A pulse channel outputs `0` whenever
//!    **either** `t < 8` **or** (`N == 0` and `target > $7FF`), **even if
//!    `E == 0` or `S == 0`** (`consensus` \[1] `SquareChannel.h:41-45`, \[2]
//!    `sweep.cpp:1-9`, `pulse.cpp:2,12`, \[3]). In particular, with `N == 0`
//!    and `S == 0`, `target = 2 * t`, so any `t >= $400` is muted even when
//!    sweep is disabled. When not muted and `length_counter > 0`, the channel
//!    outputs `duty_bit * envelope_volume` (`0..=15`).
//! 6. **Sweep divider and half-frame clock.** Writing `$4001` / `$4005` sets
//!    the sweep `reload` flag and stores divider reload value `P + 1`
//!    half-frames. On each half-frame clock (`consensus` \[1]
//!    `SquareChannel.h:47-59,180-194`, \[2] `sweep.cpp:11-28`, \[3]):
//!    - Decrement the sweep divider. If it reaches `0`:
//!      - If `E == 1`, `S > 0`, `t >= 8`, and (`N == 1` or `target <= $7FF`),
//!        commit `t = target` (updating the live 11-bit period and recalculating
//!        `target`). When `S == 0`, `t` is never modified even if `E == 1`.
//!      - Reload the divider to `P + 1`.
//!    - Then, if `reload == true`, reload the divider to `P + 1` and clear
//!      `reload = false`. (If the divider expired and `reload` was also set on
//!      the same half-frame clock, the period update still occurs before the
//!      reload flag clears.)
//!    - *Divergence:* ares tests `pulsePeriod > 8` instead of `>= 8` on sweep
//!      commit \[2] (`sweep.cpp:15`) and initializes the sweep divider to `1`
//!      \[2] (`apu.hpp:80`), whereas Mesen2 tests `>= 8` \[1]
//!      (`SquareChannel.h:183`) and initializes the divider to `0` (wrapping
//!      `u8` to `255` until reloaded). Contract adopts Mesen2 (`t >= 8`,
//!      `single-source (Mesen2)` [U-1131], [U-1136]).
//!
//! ## 2. Triangle (`$4008–$400B`)
//!
//! 1. **32-step sequence and CPU-rate timer.** The triangle channel steps
//!    through a fixed 32-entry 4-bit ramp:
//!    `15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15`
//!    (`consensus` \[1] `TriangleChannel.h:14`, \[2] `triangle.cpp:12-13`, \[3]).
//!    Its 11-bit timer period `t` (`$400A` low 8, `$400B[2:0]` high 3) is
//!    clocked **every CPU cycle** (twice the pulse timer rate), giving
//!    `t + 1` CPU cycles per step and fundamental frequency
//!    `f_CPU / (32 * (t + 1))`.
//! 2. **Counter gating (freeze, not zero).** On each timer expiry, the 5-bit
//!    sequencer index advances modulo 32 **only** while both
//!    `length_counter > 0` and `linear_counter > 0` (`consensus` \[1]
//!    `TriangleChannel.h:35-46`, \[2] `triangle.cpp:14-19`, \[3]). When either
//!    counter is `0`, the sequencer freezes and continues outputting its
//!    current step level (`0..=15`) rather than forcing `0`.
//! 3. **Linear counter (`$4008`, `$400B`).** `$4008` bit `7` is both the
//!    linear counter `control` flag and the triangle length-counter `halt`
//!    flag (subject to the §5 halt-flag delay); `$4008[6:0]` holds the 7-bit
//!    `linear_reload` value (`0..=127`). Writing `$400B` sets
//!    `linear_reload_flag = true`. On every **quarter-frame** clock
//!    (`consensus` \[1] `TriangleChannel.h:98-110`, \[2] `triangle.cpp:1-9`,
//!    \[3]):
//!    - If `linear_reload_flag` is set, load `linear_counter = linear_reload`.
//!    - Else if `linear_counter > 0`, decrement `linear_counter -= 1`.
//!    - If `control == 0`, clear `linear_reload_flag = false`. (While
//!      `control == 1`, `linear_reload_flag` remains set and reloads on every
//!      quarter-frame.)
//! 4. **Ultrasonic periods (`t < 2`) and pop / aliasing quirk.** Real hardware
//!    does **not** mute or halt the triangle channel when `t == 0` (~55.9 kHz
//!    NTSC) or `t == 1` (~28.0 kHz NTSC); the sequencer continues stepping at
//!    ultrasonic rate, and the board analog low-pass filter averages the wave
//!    near its midpoint `7.5` (`hw-measured` / `consensus` \[1]
//!    `TriangleChannel.h:39-42`, \[2] `triangle.cpp:11-22`, \[3]). Commercial
//!    drivers (for example *Mega Man 2*) write `t = 0` or `t = 1` as a silent
//!    standby state. `top-apu` **must** continue stepping the 32-step
//!    sequencer for all `t` (preserving exact phase and avoiding artificial
//!    DC-step pops when leaving `t < 2`); `top-audio`'s box-area integration
//!    naturally averages ultrasonic cycles toward `7.5` (§8). Any ultrasonic
//!    silencing override is a non-hardware hack forbidden outside
//!    `docs/process/HACKS.md`.
//! 5. **Power-on and reset state.** On cold power-on, Mesen2 sets
//!    `sequence_position = 0` (step value `15`, with initial cached output `0`
//!    until the first tick moves to step `1` = `14`, \[1] `TriangleChannel.h:50-59`),
//!    matching Visual 2A03's 5-bit power-up index `0`, whereas ares initializes
//!    `stepCounter = 16` (step value `0`, \[2] `triangle.cpp:28`). On soft
//!    reset, both Mesen2 \[1] (`ApuLengthCounter.h:47-55`) and ares \[2]
//!    (`length.cpp:20`) clear the channel enable bit while preserving the
//!    triangle length counter and halt latch, diverging from Visual 2A03 reset
//!    notes reporting `$4015` clear zeroing all four length counters. Contract
//!    adopts Mesen2 pending hardware confirmation ([U-1131]).
//!
//! ## 3. Noise (`$400C–$400F`)
//!
//! 1. **15-bit LFSR and feedback modes.** The 15-bit shift register initializes
//!    to `1` (`$0001`) at power-on and reset (`consensus` \[1]
//!    `NoiseChannel.h:22,84`, \[2] `noise.cpp:29`, \[3]). On each timer expiry:
//!    - **Mode 0 (`$400E` bit `7` = `0`, long / white noise):**
//!      `feedback = bit0 ^ bit1` (maximal sequence of `32,767` steps).
//!    - **Mode 1 (`$400E` bit `7` = `1`, short / periodic noise):**
//!      `feedback = bit0 ^ bit6` (sequence of `93` steps from seed `1`, or
//!      `31` steps on certain other seeds).
//!    - Shift right by 1 (`lfsr >>= 1`) and insert `feedback` into bit `14`
//!      (`lfsr |= feedback << 14`).
//! 2. **Early `RP2A03` revision profile note.** The earliest revisionless
//!    `RP2A03` silicon (1983 Famicom and early arcade PCBs) lacks Mode 1
//!    support (`$400E` bit `7` is ignored and feedback always uses bit `1`)
//!    and uses period `2,046` CPU cycles for `$400E` index `$F` (`hw-measured`
//!    \[3]). **`RP2A03E`**, **`RP2A03G`**, **`RP2A03H`**, **`RP2A07`**, and
//!    **`UA6527P`** all implement Mode 1 (`hw-measured` \[3], Mesen2 optional
//!    `DisableNoiseModeFlag` \[1] `NoiseChannel.h:41`). Standard console
//!    profiles enable Mode 1; an optional `Rp2a03Rev0` profile disables it
//!    ([U-1135]).
//! 3. **Output gating polarity.** The noise channel outputs `0` whenever
//!    **bit `0` of the LFSR is `1`** or `length_counter == 0`; otherwise it
//!    outputs the current envelope volume (`0..=15`) (`single-source (Mesen2)`
//!    + `NESdev` \[1] `NoiseChannel.h:27-30,47-51`, \[3]). *Divergence:* ares
//!      inverts the LFSR polarity and outputs volume when `(lfsr & 1) == 1`
//!      \[2] (`noise.cpp:4`). Contract follows hardware / Mesen2 (bit `0` = `1`
//!      mutes).
//! 4. **Noise period tables (NTSC / Dendy vs PAL).** Hardware clocks the noise
//!    period timer every APU cycle (2 CPU cycles); all table entries are exact
//!    multiples of 2 CPU cycles (`consensus` \[1] `NoiseChannel.h:14-15`,
//!    `NesApu.cpp:271-279`, \[2] `apu.cpp:292-298`, \[3]):
//!
//!    ```text
//!    Index ($400E[3:0])   0   1    2    3    4    5    6    7    8    9   10   11   12    13    14    15
//!    NTSC / Dendy (CPU)   4   8   16   32   64   96  128  160  202  254  380  508  762  1016  2034  4068
//!    NTSC / Dendy (APU)   2   4    8   16   32   48   64   80  101  127  190  254  381   508  1017  2034
//!    PAL RP2A07   (CPU)   4   8   14   30   60   88  118  148  188  236  354  472  708   944  1890  3778
//!    PAL RP2A07   (APU)   2   4    7   15   30   44   59   74   94  118  177  236  354   472   945  1889
//!    ```
//!
//!    At power-on and reset, the period is initialized from index `0` (`4` CPU
//!    cycles).
//!
//! ## 4. Delta Modulation Channel (`$4010–$4013`) and DMA handoff to `S-NES-SYS`
//!
//! 1. **Control register (`$4010`) and rate tables.** Bit `7` enables DMC IRQ
//!    (clearing bit `7` immediately clears any pending DMC IRQ flag), bit `6`
//!    enables sample looping, and bits `3..0` select the timer period in CPU
//!    cycles (`consensus` for rate tables \[1] `DeltaModulationChannel.h:11-12`,
//!    \[2] `apu.cpp:300-306`, \[3]):
//!
//!    ```text
//!    Index ($4010[3:0])    0    1    2    3    4    5    6    7    8    9   10   11   12   13   14   15
//!    NTSC / Dendy (CPU)  428  380  340  320  286  254  226  214  190  160  142  128  106   84   72   54
//!    NTSC / Dendy (APU)  214  190  170  160  143  127  113  107   95   80   71   64   53   42   36   27
//!    PAL RP2A07   (CPU)  398  354  316  298  276  236  210  198  176  148  132  118   98   78   66   50
//!    PAL RP2A07   (APU)  199  177  158  149  138  118  105   99   88   74   66   59   49   39   33   25
//!    ```
//!
//!    *Divergence on `$4010` loop bit:* ares clears an already-pending DMC IRQ
//!    if `loop == 1` is written to `$4010` \[2] (`apu.cpp:229`), whereas
//!    hardware and Mesen2 clear DMC IRQ on `$4010` **only** when bit `7`
//!    (`irq_enable`) is `0` \[1] (`DeltaModulationChannel.cpp:193-195`, \[3]).
//!    Contract follows Mesen2 (`single-source (Mesen2)` + `NESdev`). At power-on
//!    and reset, the DMC timer loads period index `0` (`428` NTSC / `398` PAL
//!    CPU cycles) and starts counting down from that full period so it does
//!    not tick on cycle 0 (`consensus` \[1] `DeltaModulationChannel.cpp:43-46`,
//!    \[2] `dmc.cpp:48`).
//! 2. **Direct load (`$4011`).** Writing `$4011` immediately latches bits
//!    `6..0` into the 7-bit DAC `output_level` (`0..=127`) and updates the
//!    channel output (`consensus` \[1] `DeltaModulationChannel.cpp:198-218`,
//!    \[2] `apu.cpp:235-237`, \[3]). On physical 2A03 silicon, a `$4011` write
//!    coinciding with a DMC timer output-unit clock can collide with the
//!    counter update and fail to apply \[3]; neither Mesen2 nor ares models
//!    this collision, which is tracked in [U-1133]. Mesen2's optional
//!    `ReduceDmcPopping` smoothing is a non-hardware hack and must not be
//!    implemented in `top-apu`.
//! 3. **Sample address (`$4012`) and length (`$4013`).**
//!    - `sample_addr = $C000 + (A * 64) = $C000 | ((A as u16) << 6)`
//!      (`$C000..=$FFC0` in 64-byte steps).
//!    - `sample_length = (L * 16) + 1 = ((L as u16) << 4) | 1` (`1..=4,081`
//!      bytes).
//!    - On cold power-on, `sample_addr = $C000` and `sample_length = 1`. On
//!      soft reset, Mesen2 preserves `$4012`/`$4013` latches \[1]
//!      (`DeltaModulationChannel.cpp:17-22`), whereas ares zeroes them \[2]
//!      (`dmc.cpp:54-55`); contract follows Mesen2 ([U-1131]).
//! 4. **Sample buffer and memory reader.** The memory reader maintains
//!    `current_addr`, `bytes_remaining`, an 8-bit `read_buffer`, and
//!    `buffer_empty` (`true` at power-on/reset). Importantly, clearing `$4015`
//!    bit `4` does **not** clear `read_buffer` or `buffer_empty`: any buffered
//!    byte is retained and played out by the output unit (verified by
//!    `dmc_tests/buffer_retained.nes` \[4]\[5]). When the `S-NES-SYS` arbiter
//!    completes a DMC DMA read and delivers `byte`:
//!    - If `bytes_remaining > 0`: store `read_buffer = byte`, set
//!      `buffer_empty = false`, increment `current_addr` wrapping **`$FFFF -> $8000`**
//!      (`consensus` \[1] `DeltaModulationChannel.cpp:71-78`, \[2] `dmc.cpp:63-66`,
//!      \[3]), and decrement `bytes_remaining`.
//!    - When `bytes_remaining` reaches `0`:
//!      - If `loop == 1`: reload `current_addr = sample_addr` and
//!        `bytes_remaining = sample_length` (never asserts DMC IRQ).
//!      - Else if `irq_enable == 1`: assert the DMC IRQ flag.
//! 5. **Output unit.** Maintains an 8-bit `shift_register`, `bits_remaining`
//!    (`8` at reset), and `silence_flag` (`true` at reset). On every DMC timer
//!    expiry (`consensus` \[1] `DeltaModulationChannel.cpp:113-155`, \[2]
//!    `dmc.cpp:16-40`, \[3]):
//!    - If `!silence_flag`: test bit `0` of `shift_register` (LSB first;
//!      Mesen2's optional `ReverseDpcmBitOrder` is a non-hardware hack). If
//!      bit `0` is `1` and `output_level <= 125`, `output_level += 2`; if bit
//!      `0` is `0` and `output_level >= 2`, `output_level -= 2` (clamped to
//!      `0..=127`). Shift `shift_register >>= 1`.
//!    - Decrement `bits_remaining`. When `bits_remaining == 0`:
//!      - Reload `bits_remaining = 8`.
//!      - If `buffer_empty`: set `silence_flag = true`.
//!      - Else: set `silence_flag = false`, load `shift_register = read_buffer`,
//!        set `buffer_empty = true`, and request a **Reload DMA** (below) if
//!        `bytes_remaining > 0` and no `$4015` load-DMA start delay is active.
//! 6. **Exact Load vs Reload DMA request handoff to `S-NES-SYS` arbiter.**
//!    The CPU/APU clock divides CPU cycles into alternating **GET** (even CPU
//!    cycle, `(cpu_cycle & 1) == 0` in Mesen2 \[1] `NesCpu.cpp:395`) and
//!    **PUT** (odd CPU cycle) phases. `top-apu` does not access memory
//!    directly; it exposes an explicit handoff to `S-NES-SYS` (`Start`,
//!    `Abort`, `read_address() -> u16`, `deliver_dma_byte(u8)`):
//!    - **Load DMA (`$4015` write with bit `4` = `1` while `bytes_remaining == 0`):**
//!      Immediately reloads `current_addr = sample_addr` and
//!      `bytes_remaining = sample_length`, and arms `transfer_start_delay`:
//!      **3 CPU cycles** after a **GET** write or **2** after a **PUT** write,
//!      so the next-read halt attempt is at **+4 GET / +3 PUT** (S-NES-SYS §3)
//!      (`single-source (Mesen2)` + `AccuracyCoin` \[1]
//!      `DeltaModulationChannel.cpp:253-264`, \[4]). (ares computes the 2/3
//!      delay from `periodCounter & 1` rather than APU GET/PUT phase \[2]
//!      `dmc.cpp:6-7`.) When `transfer_start_delay` decrements to `0`, if
//!      `buffer_empty && bytes_remaining > 0`, `top-apu` signals
//!      `DmcDmaRequest::Start` to `S-NES-SYS`. While `transfer_start_delay > 0`,
//!      if the output unit happens to empty `read_buffer`, it does **not**
//!      issue an early reload start; the pending load DMA serves the fetch
//!      (\[1] `DeltaModulationChannel.cpp:144-149`, `AccuracyCoin` \[4]).
//!    - **Reload DMA (buffer emptied during playback at `bits_remaining == 0`):**
//!      If `bytes_remaining > 0` and `transfer_start_delay == 0`, `top-apu`
//!      signals `DmcDmaRequest::Start` immediately on that APU tick
//!      (`consensus` \[1] `DeltaModulationChannel.cpp:140-150`, \[2]
//!      `dmc.cpp:29-31`, \[3]).
//!    - **Arbiter execution (`S-NES-SYS` contract):** On `Start`, the arbiter
//!      attempts to halt the CPU on a read cycle (on PAL `RP2A07`, only on an
//!      opcode-fetch read cycle \[1] `NesCpu.cpp:331-334`, [U-1132]), performs
//!      a halt read cycle, a dummy read cycle, an optional alignment cycle to
//!      land the fetch on a **GET** cycle, and the actual **GET** read at
//!      `current_addr` (total 3 or 4 CPU cycles standalone, or 1–3 additional
//!      cycles when overlapping OAM DMA whose reads/writes satisfy halt/dummy
//!      requirements), then calls `deliver_dma_byte(byte)` \[1]
//!      `NesCpu.cpp:324-447`.
//!    - **Disable delay and aborted DMA (`$4015` write with bit `4` = `0`):**
//!      Clearing `$4015` bit `4` does **not** zero `bytes_remaining`
//!      immediately; if no disable delay is already running, it arms
//!      `disable_delay` = **2 CPU cycles** on a **GET** (even) cycle or
//!      **3 CPU cycles** on a **PUT** (odd) cycle (`single-source (Mesen2)` +
//!      `NESdev` \[1] `DeltaModulationChannel.cpp:240-252,268-275`, \[3]). When
//!      `disable_delay` reaches `0`, `bytes_remaining` is cleared to `0` and
//!      `top-apu` signals `DmcDmaRequest::Abort` to `S-NES-SYS`:
//!      - If the DMA has not yet begun its halt cycle (e.g., held off by CPU
//!        write cycles), `S-NES-SYS` cancels it with **0 stolen cycles**.
//!      - If the halt cycle has just started (first DMA cycle), `S-NES-SYS`
//!        aborts after that **single halt cycle** (1 stolen CPU cycle, no
//!        sample byte fetched, buffer untouched; \[1] `NesCpu.cpp:365-378,530-545`).
//!      - *Divergence:* ares clears `lengthCounter = 0` immediately with no
//!        disable delay or abort handoff \[2] (`dmc.cpp:11-13`).
//!    - **1-byte sample implicit abort & RP2A03G/H duplication glitch:** When
//!      `sample_length == 1` and `loop == 0`, and a DMA completes near the
//!      output unit's `bits_remaining` wrap (`single-source (Mesen2)` +
//!      `AccuracyCoin` \[1] `DeltaModulationChannel.cpp:90-110`, \[3], [U-1132]):
//!      1. *Same-cycle wrap (`bits_remaining == 8 && timer == period`):* on
//!         late `RP2A03G` (~1990+) and all `RP2A03H` silicon (profile flag
//!         `dmc_sample_duplication_glitch`), the output unit immediately grabs
//!         the just-fetched byte (`shift_register = read_buffer`,
//!         `silence_flag = false`, `buffer_empty = true`), reloads
//!         `current_addr = sample_addr` and `bytes_remaining = 1`, and
//!         triggers an erroneous second full DMA from the same address,
//!         playing the 1-byte sample twice.
//!      2. *Pre-wrap APU cycle (`bits_remaining == 1 && timer < 2`):* loads
//!         `shift_register = read_buffer` (keeping `buffer_empty = false`),
//!         reloads `sample_addr`/`sample_length`, and arms `disable_delay = 3`,
//!         producing a spurious DMA that aborts after 1 halt cycle.
//! 7. **`$4015` write and read semantics.**
//!    - **Write `$4015`:** **First** clears the DMC IRQ flag (`bit 7`),
//!      **then** applies enable bits `0..4` (`P1, P2, Tri, Noise, DMC`)
//!      (`consensus` \[1] `NesApu.cpp:119-132`, \[2] `apu.cpp:251-262`, \[3]).
//!      Clearing bits `0..3` immediately zeroes those channels' length
//!      counters; clearing bit `4` arms the DMC disable delay above. Writing
//!      `$4015` never clears the Frame Counter IRQ flag.
//!    - **Read `$4015`:** Returns:
//!      - bit `0`: `pulse1.length_counter > 0`
//!      - bit `1`: `pulse2.length_counter > 0`
//!      - bit `2`: `triangle.length_counter > 0`
//!      - bit `3`: `noise.length_counter > 0`
//!      - bit `4`: `dmc.bytes_remaining > 0`
//!      - bit `5`: **internal CPU open bus** (`top-apu` leaves bit `5`
//!        undriven; `S-NES-SYS` merges bit `5` from the CPU internal data bus).
//!        Because `$4015` is read internally inside the 2A03 die, reading
//!        `$4015` **does not update the external data bus open-bus latch**
//!        (`consensus` \[1] `NesMemoryManager.cpp:133`, \[2] `timing.cpp:7`,
//!        \[3]; note Mesen2's `OpenBusHandler::GetInternalOpenBus` \[1]
//!        `OpenBusHandler.h:32-35` returns `_externalOpenBus`, tracked in
//!        [U-1136]).
//!      - bit `6`: Frame Counter IRQ flag; reading `$4015` clears the Frame
//!        Counter IRQ according to the §6.4 race rules.
//!      - bit `7`: DMC IRQ flag; reading `$4015` does **not** clear DMC IRQ.
//!
//! ## 5. Length counters and volume envelopes
//!
//! 1. **32-entry length counter table.** Bits `7..3` of `$4003`, `$4007`,
//!    `$400B`, and `$400F` index this exact hardware table (`consensus` \[1]
//!    `ApuLengthCounter.h:11`, \[2] `apu.hpp:46-51`, \[3]):
//!
//!    ```text
//!    Index ($00..$0F):  00  01  02  03  04  05  06  07  08  09  0A  0B  0C  0D  0E  0F
//!    Length:            10 254  20   2  40   4  80   6 160   8  60  10  14  12  26  14
//!    Index ($10..$1F):  10  11  12  13  14  15  16  17  18  19  1A  1B  1C  1D  1E  1F
//!    Length:            12  16  24  18  48  20  96  22 192  24  72  26  16  28  32  30
//!    ```
//!
//!    A write loads the table entry **only** while the channel's `$4015`
//!    enable bit is `1`; while disabled, writes are ignored and the counter
//!    remains `0`. On each half-frame clock, if `counter > 0` and `halt == 0`,
//!    `counter -= 1`.
//! 2. **Halt-flag delay and reload coincidence race.** Verified by Blargg's
//!    `len_reload_timing` / `apu_test` (`consensus` for core race \[1]
//!    `ApuLengthCounter.h:22-35,77-86`, `NesApu.cpp:144-152`, \[2]
//!    `length.cpp:2-16,37-54`, \[3]):
//!    - **Halt-flag write (`$4000`, `$4004`, `$4008`, `$400C`):** The new halt
//!      value (`bit 5` on Pulse/Noise, `bit 7` on Triangle) is buffered and
//!      committed **after** the current CPU cycle's frame-counter step. If a
//!      halt write lands on the exact cycle of a half-frame clock, the length
//!      counter sees the **previous** halt flag for that clock and adopts the
//!      new halt flag immediately afterward.
//!    - **Length-reload write (`$4003`, `$4007`, `$400B`, `$400F`):** The
//!      loaded table value is likewise buffered and committed **after** the
//!      current CPU cycle's frame-counter step, conditioned on whether the
//!      half-frame clock actually decremented the counter:
//!      - If the counter was nonzero and **decremented** by the coincident
//!        half-frame clock, the pending reload is **discarded** (the
//!        decremented value wins).
//!      - If the counter was **`0`** (so the half-frame clock did not
//!        decrement it), the pending reload **commits**.
//!      - If the counter was **nonzero and halted** (so the half-frame clock
//!        did not decrement it): Mesen2 checks `counter == previous_value` and
//!        **commits** the reload \[1] (`ApuLengthCounter.h:80-83`), whereas
//!        ares checks `counter == 0` and **discards** it \[2]
//!        (`length.cpp:11-14`). Contract follows Mesen2 (`single-source
//!        (Mesen2)` [U-1136]).
//! 3. **Volume envelopes (Pulse 1, Pulse 2, Noise).** Controlled by `$4000`,
//!    `$4004`, and `$400C` (`bit 5` = `loop` shared with length `halt`,
//!    `bit 4` = `constant_volume`, `bits 3..0` = `V` in `0..=15`). Writing
//!    `$4003`, `$4007`, or `$400F` sets `start = true`. On each
//!    **quarter-frame** clock (`consensus` \[1] `ApuEnvelope.h:64-78`, \[2]
//!    `envelope.cpp:5-16`, \[3]):
//!    - If `start == true`: clear `start = false`, set `decay_level = 15`,
//!      and reload `divider = V`.
//!    - Else: if `divider > 0`, decrement `divider -= 1`; otherwise reload
//!      `divider = V` (giving `V + 1` quarter-frames per decay step), and if
//!      `decay_level > 0`, decrement `decay_level -= 1`, else if `loop == 1`,
//!      wrap `decay_level = 15`.
//!    - Effective channel volume is `0` when `length_counter == 0`; otherwise
//!      `V` when `constant_volume == 1` and `decay_level` when
//!      `constant_volume == 0`. Writes to `$4000`/`$4004`/`$400C` update
//!      `constant_volume`, `V`, and `loop` immediately without setting `start`.
//!
//! ## 6. Frame counter (`$4017`)
//!
//! 1. **Exact 4-step and 5-step schedules (NTSC, PAL, Dendy).** Implemented on
//!    silicon as a 15-bit LFSR clocked every APU cycle (2 CPU cycles) \[3].
//!    Cumulative CPU cycles (and APU cycles) elapsed after sequence reset
//!    takes effect (`consensus` for NTSC/Dendy and PAL 4-step \[1]
//!    `ApuFrameCounter.h:18-23`, `NesApu.cpp:271-279`, \[2]
//!    `apu.hpp:204-211`, \[3]; `single-source (Mesen2)` + `NESdev` for PAL
//!    5-step, [U-1134]):
//!
//!    ```text
//!    Step  Action (4-step)              NTSC/Dendy CPU (APU)      PAL RP2A07 CPU (APU)
//!    0     Quarter-frame                7,457  ( 3,728.5)         8,313  ( 4,156.5)
//!    1     Half-frame (Q + H)          14,913  ( 7,456.5)        16,627  ( 8,313.5)
//!    2     Quarter-frame               22,371  (11,185.5)        24,939  (12,469.5)
//!    3     Frame IRQ set (1/3)         29,828  (14,914.0)        33,252  (16,626.0)
//!    4     Half-frame + IRQ set (2/3)  29,829  (14,914.5)        33,253  (16,626.5)
//!    5     IRQ set (3/3) + wrap to 0   29,830  (14,915.0)        33,254  (16,627.0)
//!
//!    Step  Action (5-step)              NTSC/Dendy CPU (APU)      PAL RP2A07 CPU (APU)
//!    0     Quarter-frame                7,457  ( 3,728.5)         8,313  ( 4,156.5)
//!    1     Half-frame (Q + H)          14,913  ( 7,456.5)        16,627  ( 8,313.5)
//!    2     Quarter-frame               22,371  (11,185.5)        24,939  (12,469.5)
//!    3     None                        29,829  (14,914.5)        33,253  (16,626.5)
//!    4     Half-frame (Q + H)          37,281  (18,640.5)        41,565  (20,782.5)
//!    5     None + wrap to 0            37,282  (18,641.0)        41,566  (20,783.0)
//!    ```
//!
//!    - **Quarter-frame (Q)** clocks envelopes and triangle linear counter.
//!    - **Half-frame (H)** clocks quarter-frame units **plus** length counters
//!      and pulse sweep units.
//!    - 4-step period is `29,830` CPU cycles (`~60.00 Hz` NTSC, `~59.45 Hz`
//!      Dendy) or `33,254` CPU cycles (`~50.00 Hz` PAL). 5-step period is
//!      `37,282` CPU cycles (`~48.01 Hz` NTSC, `~47.57 Hz` Dendy) or `41,566`
//!      CPU cycles (`~40.00 Hz` PAL) and never asserts Frame IRQ.
//!    - *Divergence (PAL 5-step):* ares's PAL 5-step deltas
//!      `{8313, 8314, 8312, 8320, 8312, 1}` \[2] (`apu.hpp:208-211`) place
//!      step 3 at `33,259`, step 4 at `41,571`, and wrap at `41,572` (+6 CPU
//!      cycles). Contract follows Mesen2 and `NESdev` (`41,565` / `41,566`,
//!      [U-1134]).
//! 2. **`$4017` write delay (3-or-4 CPU cycle jitter) and immediate 5-step clock.**
//!    - Writing `$4017` schedules the mode update (`bit 7`) and sequencer
//!      reset to take effect after **3 CPU cycles** if the write occurred
//!      during an APU cycle (even CPU cycle / GET) or **4 CPU cycles** if the
//!      write occurred between APU cycles (odd CPU cycle / PUT) (`consensus`
//!      \[1] `ApuFrameCounter.h:189-197`, \[2] `framecounter.cpp:13-20,74-78`,
//!      \[3]; verified by `apu_test/4-jitter.nes` \[4]\[5]).
//!    - When a write with `bit 7 == 1` (5-step mode) takes effect after the
//!      3-or-4 cycle delay, it immediately generates a combined quarter-frame
//!      and half-frame clock — **unless** a regular frame-counter step already
//!      clocked within the preceding 2-CPU-cycle lockout window (preventing
//!      double-clocking when a `$4017` write lands right on a scheduled step;
//!      `single-source (Mesen2)` \[1] `ApuFrameCounter.h:112-116,149-158`,
//!      [U-1134]).
//! 3. **`$4017` bit `6` (IRQ inhibit) and 3-cycle IRQ assertion window.**
//!    - Bit `6` (`irq_inhibit`) takes effect **immediately** on the `$4017`
//!      write cycle (not delayed by 3–4 cycles): setting `bit 6 == 1`
//!      immediately clears the Frame Counter IRQ flag and releases the CPU
//!      `/IRQ` line (`consensus` \[1] `ApuFrameCounter.h:199-204`, \[2]
//!      `framecounter.cpp:79-83`, \[3]).
//!    - At the end of a 4-step sequence (steps 3, 4, and 5: NTSC `29,828`,
//!      `29,829`, `29,830`; PAL `33,252`, `33,253`, `33,254`), the frame
//!      counter drives its IRQ-set signal across **three consecutive CPU
//!      cycles** (`consensus` \[1] `ApuFrameCounter.h:99-109`, \[2]
//!      `framecounter.cpp:36-57`, \[3]):
//!      - When `irq_inhibit == 0`: sets the `$4015` bit-6 IRQ flag and asserts
//!        CPU `/IRQ` on steps 3, 4, and 5. (*Divergence:* ares asserts CPU
//!        `/IRQ` starting on step 4 rather than step 3 \[2]
//!        `framecounter.cpp:38-51`; contract follows Mesen2, [U-1134].)
//!      - When `irq_inhibit == 1`: hardware still briefly pulses the internal
//!        `$4015` bit-6 status latch to `1` on steps 3 and 4 (`29,828` and
//!        `29,829` NTSC) without asserting CPU `/IRQ`, and clears it back to
//!        `0` on step 5 (`29,830` NTSC) (`consensus` \[1]
//!        `ApuFrameCounter.h:100-108`, \[2] `framecounter.cpp:36-57`,
//!        `AccuracyCoin` \[4]).
//! 4. **`$4015` read-clear vs simultaneous set race.** Reading `$4015` returns
//!    the current Frame IRQ flag in bit `6`, **immediately** releases the CPU
//!    `/IRQ` line (`S-NES-SYS`), and schedules the `$4015` bit-6 status latch
//!    to clear at the start of the **next APU cycle** (`+1` CPU cycle if the
//!    read landed on an even/GET cycle, `+2` CPU cycles if on an odd/PUT
//!    cycle; `consensus` \[1] `NesApu.cpp:95-100`, `ApuFrameCounter.h:207-220`,
//!    \[2] `apu.cpp:100`, `framecounter.cpp:6-11`, `AccuracyCoin` \[4]):
//!    - **Read on cycle `29,828` (step 3):** returns bit `6` = `1`, releases
//!      `/IRQ`, and schedules latch clear — **but** cycle `29,829` (step 4)
//!      immediately re-sets bit `6` and re-asserts `/IRQ` (so reading on
//!      `29,828` returns `1` without preventing the IRQ).
//!    - **Read on cycle `29,829` (step 4):** returns bit `6` = `1`, releases
//!      `/IRQ`, and schedules latch clear — **but** cycle `29,830` (step 5)
//!      immediately re-sets bit `6` and re-asserts `/IRQ` (if `!irq_inhibit`).
//!    - **Read on cycle `29,830` (step 5):** returns bit `6` = `1`, releases
//!      `/IRQ` (suppressing the interrupt), and clears bit `6` at the start of
//!      the next APU cycle (so an immediately adjacent read before the next
//!      APU cycle edge still observes bit `6` = `1`).
//!    - **Read on cycle `29,831+`:** returns bit `6` = `1`, releases `/IRQ`,
//!      and clears bit `6` at the next APU cycle boundary.
//! 5. **Power-on and reset delay.** After power-on or soft reset, the APU acts
//!    as if `$4017` were written **9 to 12 CPU cycles** before the first ROM
//!    instruction begins (`hw-measured` \[3], Blargg `apu_reset`). Mesen2
//!    models this deterministically as 8 CPU reset cycles plus a 3-cycle
//!    frame-counter write delay (**11 CPU cycles** total; \[1]
//!    `NesCpu.cpp:173-178`, `ApuFrameCounter.h:59-64`, [U-1131]). On **cold
//!    power-on**, `$4017` mode initializes to `0` (4-step) and `irq_inhibit`
//!    to `0`. On **soft reset**, `$4017` bit `7` (4-step vs 5-step mode) is
//!    **preserved**, `irq_inhibit` and the frame IRQ flag clear to `0`, and
//!    the sequencer restarts as if `(mode << 7)` were written to `$4017`
//!    (producing the immediate half-frame clock after the reset delay if
//!    5-step mode was active; `consensus` \[1] `ApuFrameCounter.h:52-64`, \[2]
//!    `framecounter.cpp:63-64`, \[3]).
//!
//! ## 7. Regional and silicon variant matrix (NTSC, PAL, Dendy, revisions)
//!
//! Dendy (`UA6527P`) pairs the PAL 6× colourburst crystal and a ÷15 CPU
//! divider with **NTSC** APU noise, DMC, and frame-counter tables (`consensus`
//! \[1] `NesApu.cpp:271-279`, `ApuFrameCounter.h:83-91`, \[2]
//! `system.cpp:69-74`, `apu.hpp:180`, \[3]).
//!
//! ```text
//! Profile            Silicon      CPU div  Ticks/CPU  APU tables  Noise M1  Duty swap  1B DMC dup
//! NtscRp2a03G        RP2A03G      /12      24         NTSC        yes       no         no (early)
//! NtscRp2a03H        RP2A03G+/H   /12      24         NTSC        yes       no         yes (U-1132)
//! NtscRp2a03Rev0     RP2A03 (0)   /12      24         NTSC*       no        no         no (U-1135)
//! PalRp2a07          RP2A07/A     /16      32         PAL         yes       no         no (U-1132)
//! DendyUa6527p       UA6527P      /15      30         NTSC        yes       no         no (U-1135)
//! DendySwappedDuty   UA6527P/6561 /15      30         NTSC        yes       yes(7<->6) no (U-1135)
//! ```
//!
//! `*` On `NtscRp2a03Rev0`, `$400E` noise period index `$F` is `2,046` CPU
//! cycles rather than `4,068`, and pin-30 test registers are absent ([U-1135]).
//!
//! ## 8. Non-linear Ricoh DAC mixer, integer formulation, stems, and canonical 48 kHz conversion
//!
//! 1. **Documented Ricoh DAC transfer equations.** Blargg's measurements of
//!    the two on-die resistor-ladder DAC pins (`hw-measured` \[3], adopted by
//!    both Mesen2 \[1] `NesSoundMixer.cpp:173-181` and ares \[2]
//!    `apu.cpp:25-44`) yield normalized output in `[0.0, ~1.0]`:
//!
//!    ```text
//!    output    = pulse_out + tnd_out
//!    pulse_out = 0                                                      if p1 + p2 == 0
//!              = 95.88 / (8128 / (p1 + p2) + 100)                       for p = p1 + p2 in 1..=30
//!    tnd_out   = 0                                                      if t == 0 && n == 0 && d == 0
//!              = 159.79 / (1 / (t/8227 + n/12241 + d/22638) + 100)      for t,n in 0..=15, d in 0..=127
//!    ```
//!
//!    Peak values: `pulse_out(30) ≈ 0.258483`, `tnd_out(15, 15, 127) ≈ 0.741516`,
//!    combined peak `≈ 0.999999`.
//! 2. **Deterministic `#![no_std]` integer / fixed-point formulation (zero floats).**
//!    Because `top-apu` and `top-audio` forbid floating-point arithmetic, both
//!    Ricoh equations are evaluated **exactly** in integer rational arithmetic
//!    scaled to **`S = 32,767`** (`0..=32,767`, fitting cleanly in `i16` before
//!    DC-blocking HPF centers the waveform into `[-32,768, 32,767]`):
//!    - **Pulse group (`PULSE_LUT: [u16; 31]`, 62 bytes):**
//!      Multiplying numerator and denominator by `25 * p` gives the exact
//!      rational identity:
//!
//!      ```text
//!      pulse_q15(0) = 0
//!      pulse_q15(p) = (32_767 * 2_397 * p + den / 2) / den,   den = 203_200 + 2_500 * p
//!      ```
//!
//!      All intermediates fit in `u32` (max numerator `2,356,274,970 < 2^32`).
//!      The 31 exact rounded values (`0..=8,470`, max error `<= 0.5 LSB`) are:
//!
//!      ```text
//!      p= 0..10:     0,  382,  754, 1118, 1474, 1821, 2160, 2491, 2815, 3132, 3442
//!      p=11..20:  3745, 4042, 4332, 4616, 4895, 5167, 5434, 5696, 5953, 6204
//!      p=21..30:  6450, 6692, 6929, 7162, 7390, 7614, 7834, 8050, 8262, 8470
//!      ```
//!
//!    - **TND group (exact `u64` rational formula, 0 bytes table — or optional
//!      `const` 64 KiB `[u16; 32_768]` table):**
//!      Because `8,227`, `12,241`, and `22,638` are pairwise coprime, their
//!      exact least common multiple is `D = 2,279,798,433,066` (42 bits), with
//!      exact integer weights:
//!      - `C_tri   = D / 8_227  = 277_111_758`
//!      - `C_noise = D / 12_241 = 186_242_826`
//!      - `C_dmc   = D / 22_638 = 100_706_707`
//!
//!      For any `(t, n, d) != (0, 0, 0)`:
//!
//!      ```text
//!      N   = (t as u64) * 277_111_758 + (n as u64) * 186_242_826 + (d as u64) * 100_706_707
//!      den = 227_979_843_306_600 + 10_000 * N          // max 425,380,548,796,600 (49 bits)
//!      num = 523_583_893 * N                           // 32_767 * 15_979 * N, max 10,335,582,986,140,067,257 (64 bits)
//!      tnd_q15(t, n, d) = ((num + (den >> 1)) / den) as u16
//!      ```
//!
//!      Every intermediate (including `num + (den >> 1) <= 10,335,795,676,414,465,557`)
//!      fits strictly inside unsigned **`u64`** (`< 2^64`) with zero overflow!
//!      Exhaustive verification over all `32,768` triples proves:
//!      - Algebraic identity with the real-valued Ricoh equation on every
//!        state; maximum rounding error across all 32,768 states is
//!        **`<= 0.500 LSB`** (`0.499951 LSB` at `S = 32,767`).
//!      - Representative witness points: `(15, 0, 0) -> 8,074`,
//!        `(0, 15, 0) -> 5,716`, `(0, 0, 127) -> 18,817`,
//!        `(15, 15, 0) -> 12,233`, `(15, 15, 127) -> 24,297`.
//!      - Peak combined sum `pulse_q15(30) + tnd_q15(15, 15, 127) = 8,470 + 24,297 = 32,767`,
//!        guaranteed never to exceed `i16::MAX`.
//!      - Because `tnd_q15` is only recomputed when `(t, n, d)` changes, direct
//!        `u64` evaluation requires zero RAM/ROM table overhead; `top-audio`
//!        may alternatively memoize or tabulate `[u16; 32_768]` (64 KiB) from
//!        the exact same `const fn` formula with identical bit-exact output.
//!      - *Why not Blargg's 203-entry 1D TND approximation?* The linear-index
//!        approximation `163.67 / (24329 / (3*t + 2*n + d) + 100)` (`203`
//!        entries, `406` bytes) deviates by up to **`424.9 LSB`** (~`1.3%`
//!        full-scale) from the exact 3-channel curve and is therefore **not**
//!        used for canonical audio.
//! 3. **Per-channel stems for debugger and `Inspect`.** `top-apu` emits
//!    piecewise-constant integer spans `(duration_cpu_cycles, ApuStems)`
//!    carrying the five raw digital channel levels:
//!    - `pulse1: u8` (`0..=15`)
//!    - `pulse2: u8` (`0..=15`)
//!    - `triangle: u8` (`0..=15`)
//!    - `noise: u8` (`0..=15`)
//!    - `dmc: u8` (`0..=127`)
//!
//!    `top-audio` exposes per-channel debugger stems (the five native channels
//!    evaluated individually through their DAC curves plus any cartridge
//!    expansion-audio stem, §9) via `AudioTap` / `Mux` (`ADR-0005 §4` \[7])
//!    while always computing the canonical mix from the coupled non-linear
//!    `pulse_q15(p1 + p2) + tnd_q15(t, n, d)` equation (capturing real
//!    hardware DMC-induced triangle/noise volume ducking).
//! 4. **Deterministic conversion to canonical 48 kHz signed stereo (`ADR-0005 §4`).**
//!    - Output sample `n` lands at exact rational half-master tick
//!      `floor(n * 39_375 / 44)` (NTSC) or `floor(n * 709_379 / 640)` (PAL and
//!      Dendy), computed in `u128` / integer remainder arithmetic with zero
//!      floating-point drift (`ADR-0002`, `ADR-0005 §4` \[7]).
//!    - Over each `[grid_tick(n - 1), grid_tick(n))` interval, `top-audio`
//!      integrates the piecewise-constant `pulse_q15 + tnd_q15` (plus any
//!      board-routed expansion-audio integer signal) in an `i64` box-area
//!      accumulator weighted by exact half-master tick duration (naturally
//!      averaging ultrasonic `t < 2` triangle waves to their `7.5` mean).
//!    - Dividing by the interval width yields a mono sample, which passes
//!      through a single pinned deterministic fixed-point **Q16 first-order
//!      DC-blocking HPF** (`90 Hz` nominal at 48 kHz, `a = 64_768 / 65_536`,
//!      `y[n] = ((64_768 * (y[n - 1] + (x[n] << 16) - (x[n - 1] << 16))) >> 16)`
//!      in `i64` arithmetic), duplicates to `[left, right]` for mono consoles,
//!      and saturates once to `[i16; 2]`.
//!    - **Serialized mixer state:** Per `ADR-0005 §4`, the exact rational
//!      sample-grid phase (sample index / fractional tick remainder), partial
//!      interval area accumulator (`i64`), elapsed ticks in current interval,
//!      previous raw DAC level, and HPF `x_prev`/`y_prev` (`i64`) are machine
//!      state stored in the mixer savestate chunk so splits, rewinds, and
//!      savestate loads continue bit-identically.
//!
//! ## 9. Analogue output filters and expansion-audio routing
//!
//! 1. **Per-console analog output filters.** Physical consoles place distinct
//!    passive/active RC filter stages after the 2A03/2A07 DAC summing node
//!    (\[2] `apu.cpp:20-23`, \[3], [U-1130]):
//!    - **NES-001 (front-loader, NTSC and PAL):** first-order **90 Hz HPF**,
//!      first-order **440 Hz HPF** (in the RCA/RF coupling path), and
//!      first-order **14 kHz LPF** (plus a high-frequency second-order LPF
//!      above the audible band).
//!    - **NES-101 (top-loader):** RF-only output stage with board-specific RC
//!      coupling; exact measured transfer curve is open ([U-1130]).
//!    - **Famicom (`HVC-001`):** simpler first-order **37 Hz HPF** feeding the
//!      RF modulator (passing noticeably deeper bass than `NES-001` \[3]).
//!    - **AV Famicom (`HVC-101`):** uses a `BU3270S` audio mixing/buffer IC
//!      whose attenuation and expansion-audio balance differ from `HVC-001`
//!      ([U-1130]).
//!
//!    For deterministic integer presentation filters in `top-enhance` at
//!    `48,000 Hz` (outside canonical digests, `ADR-0005 §4`), first-order
//!    exponentially matched Q16 (`scale = 65_536`) coefficients are:
//!    - `37 Hz HPF` (`HVC-001`): `a = 65_219 / 65_536` (`y[n] = a * (y[n-1] + x[n] - x[n-1])`)
//!    - `90 Hz HPF` (`NES-001`): `a = 64_768 / 65_536`
//!    - `440 Hz HPF` (`NES-001`): `a = 61_868 / 65_536`
//!    - `14 kHz LPF` (`NES-001`): `alpha = 55_050 / 65_536` (impulse-invariant)
//!      or `42_400 / 65_536` (RC Euler), `y[n] = y[n-1] + alpha * (x[n] - y[n-1])`.
//! 2. **Expansion-audio routing per console.**
//!    - **Stock Famicom (`HVC-001` and `HVC-101`):** Cartridge edge **pin 45**
//!      carries mixed 2A03 audio *from* the console into the cartridge, and
//!      **pin 46** returns audio *to* the console amplifier (`hw-measured` \[3]).
//!      Standard cartridges bridge pins 45 and 46 directly; expansion-audio
//!      cartridges (FDS `HVC-022`, Konami `VRC6` / `VRC7`, Nintendo `MMC5`,
//!      Namco `163`, Sunsoft `5B`) mix their synthesizer output into pin 46
//!      before it returns to the console.
//!    - **Stock NES (`NES-001` and `NES-101`):** The 72-pin cartridge slot has
//!      **no** audio return loop wired to the motherboard audio mixer on an
//!      unmodified console (`hw-measured` \[3]). On `NES-001`, expansion audio
//!      only enters the mix when a user bridges bottom expansion-port pin 3
//!      (audio in) to cartridge `EXP6` (72-pin pin 54, typically via a 47 kΩ
//!      resistor); `NES-101` omits the bottom expansion port and leaves pin 54
//!      unpopulated.
//!    - **Tower of Power profile policy:** `Famicom` (`HVC-001`, `HVC-101`)
//!      and `Dendy` profiles mix cartridge expansion audio by default; stock
//!      `NES-001` and `NES-101` profiles mute cartridge expansion audio unless
//!      the user explicitly selects a hardware-modded `NES-001 (EXP audio mod)`
//!      board profile (board identity per `ADR-0005 §4`). Reference expansion
//!      gain ratios are tracked in [U-1130] (Mesen2 uses fixed linear weights
//!      in `NesSoundMixer.cpp:181-188` \[1]).
//!
//! ## 10. Emulator divergence summary
//!
//! Where accurate references disagree on M-NES APU behavior, **Mesen2**
//! (`b9fa69dd`) is the contract (`single-source (Mesen2)`) per
//! `docs/process/CLEAN-ROOM.md`:
//!
//! ```text
//! Area                          Mesen2 (contract)               ares (f14ca405)                  Unknown
//! Noise LFSR bit-0 polarity     bit 0 == 1 mutes (matches HW)   bit 0 == 1 outputs (inverted)    —
//! Pulse sweep t == 8 update     allowed (period >= 8)           blocked (period > 8)             U-1136
//! Sweep divider power-on init   0 (wraps to 255 until reload)   1                                U-1131
//! Triangle power-on step        index 0 (value 15, cached 0)    index 16 (value 0)               U-1131
//! Length reload when halted     commits (counter == prev)       discards (requires counter == 0) U-1136
//! DMC $4010 loop=1 vs IRQ       only irq_en=0 clears DMC IRQ    loop=1 also clears DMC IRQ       —
//! DMC $4012/$4013 soft reset    preserved ($C000/1 at cold)     zeroed on cold and soft reset    U-1131
//! DMC $4015 load delay phase    2/3 CPU cyc on GET/PUT phase    2/3 CPU cyc on periodCounter&1   —
//! DMC $4015 disable / abort     2/3-cyc delay + 1-cyc abort     immediate zero, no abort         U-1132
//! DMC 1-byte dup / pre-wrap     modeled (profiled dup glitch)   not modeled                      U-1132
//! PAL DMA start gating          opcode-fetch reads only         any CPU read                     U-1132
//! PAL 5-step frame wrap         41,565 / 41,566 CPU cycles      41,571 / 41,572 CPU cycles       U-1134
//! NTSC step-3 /IRQ edge         asserted at 29,828..29,830      asserted at 29,829..29,830       U-1134
//! $4017 step lockout window     2-CPU-cycle double-clock guard  not modeled                      U-1134
//! Board analog filters          blip_buf only (no board EQ)     fixed 90/440 Hz HPF + 14 kHz LPF U-1130
//! ```
//!
//! ## 11. Hardware test ROM witnesses (`corpus/testroms/nes.sha256`)
//!
//! All SHA-256 digests below come from `corpus/testroms/nes.sha256` \[5].
//! Built-in expectations are `single-source (test author)` until backed by a
//! published hardware log; ROM bytes are never committed.
//!
//! - **`AccuracyCoin`** (`100thCoin/AccuracyCoin @ 1de8bbcc`):
//!   `a4af6a36a575df33e0c7e5f8e96c271b90b1e495bdf5368013748a779c08a4d8`
//!   (`testroms/nes/AccuracyCoin/AccuracyCoin.nes`) — covers APU length
//!   counters, `$4015` read-clear next-APU-cycle timing, inhibited frame-IRQ
//!   pulse, DMC load/reload DMA timing, aborted DMA, and 1-byte duplication.
//! - **Blargg `apu_test`** (`christopherpow/nes-test-roms @ 95d8f621`):
//!   - `00d4722bae1c82a14528dd3220462d3fb9ce4b14b8cec996619dea23e07fef0a` — `apu_test/apu_test.nes`
//!   - `aacf86c1d773badd11392e54506a43a06a3dd0b67a4c255909d1daf770a4a1e2` — `1-len_ctr.nes`
//!   - `c002ff1483b4dfb36a6eb004d49739cd58a2dff16e0bac167d5a7c12235caeeb` — `2-len_table.nes`
//!   - `dd888551665937391a2d691b1f96d1858316dbfce4951306146e9e396367f079` — `3-irq_flag.nes`
//!   - `bff573d72d0f134fe307f0bb8b968b8d2ffdb85e8aadad9c152839068d6db32a` — `4-jitter.nes`
//!   - `4d88f8cc0b21303dc151af4d0f4169d79284634a73082d7ea1ae5cfafedd1e46` — `5-len_timing.nes`
//!   - `fc1daff82dd1a49c7c1242392ffbf1c6f44fb70156868582117f2a844cc4dffd` — `6-irq_flag_timing.nes`
//!   - `547324867ee0ba2aa11401001d8d1288530aa4e0ecaaac1667ce79980a388ec1` — `7-dmc_basics.nes`
//!   - `5d9a79a505b37fa277cacc95a362f7e2a56e59ace7a698213d78432cc06a8867` — `8-dmc_rates.nes`
//! - **Blargg `dmc_tests`**:
//!   - `32aaccfa2fda811d1127feeaf4dcf36cf1803cca866800c71815dfb86254daae` — `buffer_retained.nes`
//!   - `346c182ce408280a4fb14513f18ae519b135136a250ed3738abc295a6a1b2208` — `latency.nes`
//!   - `ef18582e0625dfe522bdf2f8b0b16cd221c630940fbc97c52c8cf23832ce92bd` — `status.nes`
//!   - `81013c38721e966f037969aae7c66a5f904fc706f96437910b93f7262cb77a70` — `status_irq.nes`
//! - **DMC / OAM DMA and CPU IRQ interaction tests**:
//!   - `a2e0fa3f6f155cbe0b8c9517b2f6a57f1fd68f13711c11d6d2fe5676c522d7b2` — `dmc_dma_during_read4/dma_2007_read.nes`
//!   - `54c75d491c685fb4cfff281bcf3e199a41e95f6c523e2b0607d67ba039f19f84` — `dmc_dma_during_read4/dma_2007_write.nes`
//!   - `c6af72e11c197b449129921a9992db2351d9121bb593b3d0ab71895b646b0ebe` — `dmc_dma_during_read4/dma_4016_read.nes`
//!   - `779e6e7db863a7405a3dda8723b8517a23d271e78ce4802970fb0a7d3039ce6b` — `dmc_dma_during_read4/double_2007_read.nes`
//!   - `bc5281ca3f12a6d0ac9fe1a5e727ecc3cac5fc6a47f45ac130d644f0dbd522cf` — `dmc_dma_during_read4/read_write_2007.nes`
//!   - `db3199bc1b0bdc07a316b3ab999d8fd8bb361456d2154e364c132cb06a26a10f` — `sprdma_and_dmc_dma/sprdma_and_dmc_dma.nes`
//!   - `3789f5134b0561b4344e3f4ce08b4d2a416f67435e083917a80d87fdb9d3583c` — `sprdma_and_dmc_dma/sprdma_and_dmc_dma_512.nes`
//!   - `6d7b4c1947ada64679af56cf0c227286b2408afe1747dfaa4dc7363d57ff87f6` — `cpu_interrupts_v2/rom_singles/4-irq_and_dma.nes`
//!   - `3e4e974a57b82247861576bc855b589fa6d00291ec159f79795c9e3f50c39fef` — `instr_misc/rom_singles/04-dummy_reads_apu.nes`
//!
//! # Known unknowns
//!
//! - [U-1130] — Board analog filters, per-step DAC non-linearity, and expansion-audio mixing balance.
//! - [U-1131] — APU power-on and soft-reset state (triangle phase, soft-reset length survival, sweep divider, and reset delay).
//! - [U-1132] — DMC 1-byte sample duplication glitch, implicit abort window, and PAL DMA revision matrix.
//! - [U-1133] — DMC `$4011` direct-load write collision and pin-30 test registers `$4018–$401A`.
//! - [U-1134] — PAL RP2A07 5-step frame counter period, NTSC cycle-29828 `/IRQ` edge, and `$4017` tick lockout.
//! - [U-1135] — Early revisionless RP2A03 and Dendy / famiclone UA6527P audio variants.
//! - [U-1136] — Length-counter halted reload race, `t == 8` sweep boundary, and `$4015` bit-5 internal open bus.
//!
//! # References
//!
//! 1. Sour (`SourMesen`) and contributors, [Mesen2 at b9fa69ddc6d0](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2)
//!    (M-NES reference authority): `Core/NES/NesConstants.h:1-28`,
//!    `Core/NES/APU/NesApu.h:1-78`, `Core/NES/APU/NesApu.cpp:1-304`,
//!    `Core/NES/APU/SquareChannel.h:1-256`, `Core/NES/APU/TriangleChannel.h:1-164`,
//!    `Core/NES/APU/NoiseChannel.h:1-155`, `Core/NES/APU/DeltaModulationChannel.h:1-64`,
//!    `Core/NES/APU/DeltaModulationChannel.cpp:1-335`, `Core/NES/APU/ApuFrameCounter.h:1-237`,
//!    `Core/NES/APU/ApuLengthCounter.h:1-122`, `Core/NES/APU/ApuEnvelope.h:1-96`,
//!    `Core/NES/APU/ApuTimer.h:1-97`, `Core/NES/NesSoundMixer.h:1-71`,
//!    `Core/NES/NesSoundMixer.cpp:1-232`, `Core/NES/NesCpu.cpp:95-185,324-570`,
//!    `Core/NES/NesMemoryManager.cpp:124-145`, `Core/NES/OpenBusHandler.h:1-60`.
//! 2. ares contributors, [ares at f14ca4059b78](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558)
//!    (comparison emulator): `ares/fc/apu/apu.hpp:1-231`,
//!    `ares/fc/apu/apu.cpp:1-308`, `ares/fc/apu/pulse.cpp:1-31`,
//!    `ares/fc/apu/sweep.cpp:1-30`, `ares/fc/apu/triangle.cpp:1-33`,
//!    `ares/fc/apu/noise.cpp:1-30`, `ares/fc/apu/dmc.cpp:1-80`,
//!    `ares/fc/apu/length.cpp:1-56`, `ares/fc/apu/envelope.cpp:1-17`,
//!    `ares/fc/apu/framecounter.cpp:1-85`, `ares/fc/cpu/timing.cpp:1-122`,
//!    `ares/fc/cpu/memory.cpp:1-86`, `ares/fc/system/system.cpp:45-75`.
//! 3. `NESdev` contributors and `Visual6502` (`Quietust`, `Blargg`, `kevtris`,
//!    `Fiskbit`, `Lidnariq`), [NESdev Wiki — APU](https://www.nesdev.org/wiki/APU),
//!    [APU Pulse](https://www.nesdev.org/wiki/APU_Pulse),
//!    [APU Sweep](https://www.nesdev.org/wiki/APU_Sweep),
//!    [APU Triangle](https://www.nesdev.org/wiki/APU_Triangle),
//!    [APU Noise](https://www.nesdev.org/wiki/APU_Noise),
//!    [APU DMC](https://www.nesdev.org/wiki/APU_DMC),
//!    [APU Length Counter](https://www.nesdev.org/wiki/APU_Length_Counter),
//!    [APU Envelope](https://www.nesdev.org/wiki/APU_Envelope),
//!    [APU Frame Counter](https://www.nesdev.org/wiki/APU_Frame_Counter),
//!    [APU Mixer](https://www.nesdev.org/wiki/APU_Mixer),
//!    [DMA](https://www.nesdev.org/wiki/DMA),
//!    [Cycle reference chart](https://www.nesdev.org/wiki/Cycle_reference_chart),
//!    and [RP2A03 / Visual 2A03](https://www.nesdev.org/wiki/2A03).
//! 4. Shay Green (`Blargg`), `apu_test`, `dmc_tests`, `dmc_dma_during_read4`,
//!    `sprdma_and_dmc_dma`, `cpu_interrupts_v2`, and `instr_misc`
//!    (`christopherpow/nes-test-roms @ 95d8f621ae55cee0d09b91519a8989ae0e64753b`);
//!    `100thCoin`, [AccuracyCoin](https://github.com/100thCoin/AccuracyCoin)
//!    (`1de8bbccff1487e16a247c1f03627b515823df7d`).
//! 5. Tower of Power, `corpus/testroms/nes.sha256` (pinned NES test-ROM SHA-256
//!    manifest).
//! 6. Tower of Power, `crates/top-6502/src/lib.rs` (Ricoh RP2A03 / RP2A07 CPU
//!    bus protocol and NMOS profile).
//! 7. Tower of Power, [ADR-0002][adr0002], [ADR-0005][adr0005],
//!    `crates/top-audio/src/lib.rs`, `docs/process/CLEAN-ROOM.md`, and
//!    `docs/process/HACKS.md`.
//!
//! # Provenance
//!
//! Stage 1 clean-room research for `S-NES-APU` (issue `#504`, epic `#353`
//! M-NES) was performed by `gemini-4-neon` on 2026-12-20. The researcher
//! inspected Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`), ares
//! (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`), and public `NESdev` / Visual
//! 2A03 documentation, with **zero original vendor source exposure**. Under
//! `docs/process/CLEAN-ROOM.md`, the Stage 1 researcher (`gemini-4-neon`) must
//! not implement `top-apu`; a separate Stage 2 agent implements `top-apu`
//! strictly from this header and tests without opening reference emulator code.
//!
//! [adr0002]: ../../../docs/adr/0002-timebase-and-scheduling.md
//! [adr0005]: ../../../docs/adr/0005-presentation-enhancement-integrity.md
//! [U-1130]: ../../../docs/unknowns/U-1130-nes-apu-analog-filters-and-board-dac-curves.md
//! [U-1131]: ../../../docs/unknowns/U-1131-nes-apu-power-on-and-soft-reset-state.md
//! [U-1132]: ../../../docs/unknowns/U-1132-nes-apu-dmc-1byte-duplication-and-pal-dma-revisions.md
//! [U-1133]: ../../../docs/unknowns/U-1133-nes-apu-4011-write-collision-and-test-registers.md
//! [U-1134]: ../../../docs/unknowns/U-1134-nes-apu-pal-frame-counter-5step-and-irq-edge.md
//! [U-1135]: ../../../docs/unknowns/U-1135-nes-apu-early-rev0-and-dendy-clone-variants.md
//! [U-1136]: ../../../docs/unknowns/U-1136-nes-apu-length-counter-and-sweep-corner-races.md
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod debug;
mod dmc;
mod frame;
mod mixer;
mod noise;
mod pulse;
mod resampler;
mod state;
mod triangle;

#[cfg(test)]
mod tests;

pub use debug::{
    ApuDebugSnapshot, ApuDmcView, ApuEnvelopeView, ApuFrameCounterView, ApuNoiseView, ApuPulseView,
    ApuTriangleView,
};
pub use dmc::{DmcDmaAction, DmcDmaKind};
pub use frame::FrameState;
pub use mixer::{
    ApuStems, ExpansionAudioRouting, NES_APU_SOURCE, NesMixerRevision, PULSE_LUT, mix,
    mix_versioned,
};
pub use resampler::{NesOutputFilter, Resampler};
pub use state::{ApuState, NesApu, NesApuRevision};
