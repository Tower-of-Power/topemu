// SPDX-License-Identifier: MPL-2.0
//! Game Boy family APU — 4-channel PSG (DMG-CPU, MGB, SGB, CPU CGB, CPU AGB).
//!
//! # Used in
//!
//! Game Boy (DMG-0 through DMG-C), Game Boy Pocket and Game Boy Light (MGB),
//! Super Game Boy and Super Game Boy 2 (SGB / SGB2), Game Boy Color (CPU CGB
//! revisions 0, A, B, C, D and E), and Game Boy Advance / SP / Game Boy Player
//! (CPU AGB) both in Game Boy compatibility mode (`gb-agb`, M-GB) and as the
//! legacy PSG block inside native GBA audio (M-GBA). All share the same four
//! sound generators and 512 Hz frame sequencer, with silicon-revision and
//! host-mode differences specified below as explicit variants \[1]\[2]\[4]\[5]\[6]
//! (`consensus` for the shared core; `single-source (SameBoy)` where GB/CGB/AGB-GB
//! revisions diverge; AGB native extensions settled in `# Cross-plan contract
//! with M-GBA (#462)`).
//!
//! # Overview
//!
//! Four specialized digital sound generators share a master stereo mixer and
//! control block:
//!
//! - **CH1**: variable-duty square pulse with automatic period sweep and volume
//!   envelope (`$FF10–$FF14`).
//! - **CH2**: variable-duty square pulse with volume envelope (`$FF16–$FF19`).
//! - **CH3**: 4-bit programmable wavetable channel reading 32 nibbles from
//!   16-byte Wave RAM (`$FF1A–$FF1E`, `$FF30–$FF3F`; two 16-byte banks in
//!   native AGB mode).
//! - **CH4**: 15-bit / 7-bit LFSR pseudo-random noise with volume envelope
//!   (`$FF20–$FF23`).
//! - **Global control & optional external `VIN`**: master volume and `VIN`
//!   routing (`NR50`), per-channel stereo routing (`NR51`), master power and
//!   read-only channel status (`NR52`), plus CGB/AGB digital output readback
//!   (`PCM12`, `PCM34`) (`consensus` \[1]\[2]\[4]\[5]\[6]).
//!
//! **Clocks and dividers.** The standard crystal is `4,194,304 Hz` (`2^22 Hz`)
//! on DMG, MGB, SGB2 and CGB (`consensus` \[2]\[3]). (SGB1 derives its clock
//! from SNES master ÷ 5, ~2.4% faster; SGB2 restores `20.971520 MHz / 5 =
//! 4,194,304 Hz` \[3].) The APU runs at fixed crystal-derived rates regardless
//! of CGB double-speed CPU mode (`consensus` \[1]\[2]):
//!
//! ```text
//! Clock / event                       Rate (Hz)       Ticks @ 2^24 Hz   APU ticks (2 MHz)
//! Project scheduler grid (Gb / Gba)   16,777,216      1                 —
//! GB dot / T-cycle (normal speed)      4,194,304      4                 —
//! APU base step / CH3 period divider   2,097,152      8                 1
//! CH1 & CH2 period divider / sweep     1,048,576      16                2
//! CH4 base prescaler (R = 0)             524,288      32                4
//! Frame sequencer (DIV-APU edge)             512      32,768            4,096
//! Length counters (steps 0, 2, 4, 6)         256      65,536            8,192
//! CH1 frequency sweep (steps 2, 6)           128      131,072           16,384
//! Volume envelopes (step 7)                   64      262,144           32,768
//! Canonical 48 kHz PCM pair               48,000      131,072 / 375     16,384 / 375
//! ```
//!
//! **Outputs.** Each channel produces a 4-bit digital level `0..=15` (zero when
//! inactive). On DMG/MGB/SGB/CGB, four per-channel DACs translate enabled digital
//! values to inverted bipolar levels, sum into Left and Right via `NR51` (plus
//! optional cartridge `VIN`), scale by `NR50` (`1..=8`), and pass through analog
//! AC-coupling high-pass filters. On AGB, mixing is digital with no per-channel
//! analog DACs and no `VIN` input. `top-gb-apu` is strictly `#![no_std]` with
//! zero floating-point arithmetic; it exposes per-channel digital stems and
//! exact integer spans to `top-audio` for canonical 48 kHz projection (§11).
//!
//! **Evidence tags** follow `docs/process/CLEAN-ROOM.md`: `hw-measured`,
//! `official`, `consensus` (≥ 2 independent accurate sources agree),
//! `single-source (<name>)` (`SameBoy` decides M-GB divergences; `NanoBoyAdvance`
//! settles M-GBA native AGB divergences in #495), and `unknown` (`U-2030..U-2038`).
//!
//! # Register / port map
//!
//! GB/CGB/AGB-GB addresses are `$FF10–$FF3F` and `$FF76–$FF77`. Unimplemented
//! or write-only bits read back as **`1`** on GB/CGB/AGB-GB (column `Read OR`,
//! `consensus` \[1]\[2]\[4]\[5]\[6]). Native GBA addresses (`$0400_0060–$0400_009F`)
//! map the same fields into 16-bit halfwords whose unused/write-only bits read
//! back as **`0`** (`consensus` \[5]\[6], see `# Cross-plan contract with M-GBA (#462)`).
//!
//! ```text
//! GB addr  Name   GBA addr    Read OR  Access  Bit fields (MSB .. LSB)
//! $FF10    NR10   $0400_0060  $80      R/W     7:-  6..4:sweep pace  3:dir(1=sub)  2..0:shift
//! $FF11    NR11   $0400_0062  $3F      R/W,W   7..6:duty(RW)  5..0:length load(W)
//! $FF12    NR12   $0400_0063  $00      R/W     7..4:init vol  3:env dir(1=up)  2..0:env pace
//! $FF13    NR13   $0400_0064  $FF      W       7..0:period low
//! $FF14    NR14   $0400_0065  $BF      W,R/W   7:trigger(W)  6:len en(RW)  5..3:-  2..0:period hi(W)
//! $FF15    (none) —           $FF      —       unused
//! $FF16    NR21   $0400_0068  $3F      R/W,W   7..6:duty(RW)  5..0:length load(W)
//! $FF17    NR22   $0400_0069  $00      R/W     7..4:init vol  3:env dir(1=up)  2..0:env pace
//! $FF18    NR23   $0400_006C  $FF      W       7..0:period low
//! $FF19    NR24   $0400_006D  $BF      W,R/W   7:trigger(W)  6:len en(RW)  5..3:-  2..0:period hi(W)
//! $FF1A    NR30   $0400_0070  $7F      R/W     7:DAC en  [GBA: 6:bank  5:dim]  4..0:-
//! $FF1B    NR31   $0400_0072  $FF      W       7..0:length load (256 - val)
//! $FF1C    NR32   $0400_0073  $9F      R/W     [GBA: 7:force 75%]  6..5:output level  4..0:-
//! $FF1D    NR33   $0400_0074  $FF      W       7..0:period low
//! $FF1E    NR34   $0400_0075  $BF      W,R/W   7:trigger(W)  6:len en(RW)  5..3:-  2..0:period hi(W)
//! $FF1F    (none) —           $FF      —       unused
//! $FF20    NR41   $0400_0078  $FF      W       7..6:-  5..0:length load (64 - val)
//! $FF21    NR42   $0400_0079  $00      R/W     7..4:init vol  3:env dir(1=up)  2..0:env pace
//! $FF22    NR43   $0400_007C  $00      R/W     7..4:clock shift  3:7-bit LFSR  2..0:divisor code
//! $FF23    NR44   $0400_007D  $BF      W,R/W   7:trigger(W)  6:len en(RW)  5..0:-
//! $FF24    NR50   $0400_0080  $00      R/W     7:VIN L  6..4:vol L(0..7)  3:VIN R  2..0:vol R(0..7)
//! $FF25    NR51   $0400_0081  $00      R/W     7..4:CH4..1 Left  3..0:CH4..1 Right
//! $FF26    NR52   $0400_0084  $70      R/W,R   7:APU power(RW)  6..4:-  3..0:CH4..1 active(R)
//! $FF27–2F (none) —           $FF      —       unused
//! $FF30–3F WAVE   $0400_0090  $00      R/W     16 bytes = 32 x 4-bit samples (hi nibble first)
//! $FF76    PCM12  (not GBA)   $00*     R       7..4:CH2 digital(0..15)  3..0:CH1 digital(0..15)
//! $FF77    PCM34  (not GBA)   $00*     R       7..4:CH4 digital(0..15)  3..0:CH3 digital(0..15)
//! ```
//!
//! `*` `PCM12`/`PCM34` exist on CGB and AGB-GB only; DMG, MGB and SGB return `$FF`
//! (`consensus` \[1]\[2]\[5]\[6]). GBA-only control registers (`SOUNDCNT_H` at
//! `$0400_0082`, `SOUNDBIAS` at `$0400_0088`, and Direct Sound FIFOs at
//! `$0400_00A0–$0400_00A7`) live outside `top-gb-apu` (see `#462` section).
//!
//! # Behaviour and quirks
//!
//! ## 1. Frame sequencer (512 Hz) and DIV-APU coupling
//!
//! 1. **Clock source.** In GB/CGB/AGB-GB modes, the 512 Hz frame sequencer is
//!    clocked by the **falling edge** (`1 -> 0`) of a bit in the 16-bit internal
//!    system counter (`div_counter`, where visible `DIV` at `$FF04` is bits
//!    15..8): **bit 12** (`$1000`, visible `DIV` bit 4) in normal speed and
//!    **bit 13** (`$2000`, visible `DIV` bit 5) in CGB double speed (`consensus`
//!    \[1]\[2]\[5], `Core/timing.c:260–281`, `src/Audio_details.md:62–76`,
//!    `src/gb/timer.c:34–38,85–87`). Both produce 512 Hz nominal cadence.
//!    Gambatte and ares run a free-running 512 Hz counter uncoupled from `DIV`
//!    (`divergence`, §12).
//! 2. **Step schedule.** An 8-step modulo counter advances on every falling edge
//!    while the APU is powered on (`NR52.7 = 1`), starting so the first falling
//!    edge after power-on is step 0 (`consensus` \[1]\[2]\[4]\[5]\[6]):
//!
//!    ```text
//!    Step   Length (256 Hz)   CH1 Sweep (128 Hz)   Envelope (64 Hz)
//!    0      Clock             —                    —
//!    1      —                 —                    —
//!    2      Clock             Clock                —
//!    3      —                 —                    —
//!    4      Clock             —                    —
//!    5      —                 —                    —
//!    6      Clock             Clock                (countdown dec in SameBoy)
//!    7      —                 —                    Clock (step volume)
//!    ```
//!
//!    In `SameBoy`'s hardware-derived split (`Core/apu.c:716–820`, `Core/timing.c:270–281`,
//!    `single-source (SameBoy)`), step 6 decrements each active channel's
//!    envelope countdown, the intervening **rising edge** (`0 -> 1`) of the same
//!    DIV bit reloads a zero countdown from `NRx2[2:0]` and latches the envelope
//!    clock/lock flip-flop, and step 7 applies the volume increment/decrement if
//!    that latch is armed. This produces the same 64 Hz step-7 envelope cadence
//!    while naturally reproducing trigger-before-step-7 timing (§6).
//! 3. **Power-on skip-first-edge glitch.** If `NR52.7` transitions `0 -> 1` while
//!    the tapped DIV bit (bit 12 normal / bit 13 double) is already `1`, the very
//!    first subsequent DIV-APU falling edge is skipped (`consensus` \[1]\[5],
//!    `Core/apu.c:1254–1260,704–714`, `src/gb/audio.c:559–561`; omitted in
//!    Gambatte and ares).
//! 4. **DIV writes.** Any write to `$FF04` clears the entire 16-bit system
//!    counter to 0. If the tapped DIV bit was `1` before the write, the forced
//!    `1 -> 0` transition clocks the frame sequencer immediately (`consensus`
//!    \[1]\[2]\[5]). Repeated `DIV` writes can either accelerate or stall length,
//!    sweep and envelope clocks.
//! 5. **STOP and speed switch.** `STOP` clears `div_counter` to 0 (triggering a
//!    falling edge if the tapped bit was `1`). While stopped, DMG/MGB/SGB halt
//!    the 2 MHz APU clock whereas CGB/AGB keep the 2 MHz APU clock running while
//!    `DIV` remains frozen at 0 (`single-source (SameBoy)` \[1]
//!    `Core/timing.c:286–292`, `Core/apu.c:917`). Toggling CGB double speed swaps
//!    the tapped bit between bit 12 and bit 13; whether a speed toggle alone can
//!    produce a spurious edge is tracked in [U-2030].
//!
//! ## 2. Channel 1 — pulse with frequency sweep (`$FF10–$FF14`)
//!
//! 1. **Wave duty.** `NR11[7:6]` selects one of four 8-step patterns, stepped at
//!    the period divider rate (`consensus` \[1]\[2]\[4]\[5], `Core/apu.c:127–132`,
//!    `src/gb/audio.c:45–50`, `duty_unit.cpp:20`; ares `square1.cpp:10–13` uses
//!    a phase-shifted table, §12):
//!
//!    ```text
//!    Code   Duty    Steps 0..7 (0 = digital 0, 1 = current volume)
//!    00     12.5%   0 0 0 0 0 0 0 1
//!    01     25.0%   1 0 0 0 0 0 0 1
//!    10     50.0%   1 0 0 0 0 1 1 1
//!    11     75.0%   0 1 1 1 1 1 1 0
//!    ```
//!
//!    The 3-bit duty step index is **not** reset on channel trigger; it resets to
//!    0 only when the APU is powered off (`NR52.7 = 0`) (`consensus` \[1]\[2]).
//!    When triggering from inactive, the first step's digital output is suppressed
//!    to `0` until the first divider expiry (except under the CGB-D/E phantom-step
//!    condition below) (`consensus` \[1]\[2]).
//! 2. **Period divider and trigger alignment.** The 11-bit period value `X` comes
//!    from `NR14[2:0] << 8 | NR13`. An up-counter clocked at `1,048,576 Hz`
//!    (every 2 APU ticks = 16 scheduler ticks) reloads `X` on overflow from
//!    `$7FF`, yielding `(2048 - X)` 1 MHz ticks (`2 * (2048 - X)` 2 MHz APU ticks)
//!    per duty step and tone frequency `131,072 / (2048 - X) Hz` (`consensus`
//!    \[1]\[2]\[4]\[5]\[6]). Writing `NR13`/`NR14` without trigger does not reload
//!    the active countdown until the current step finishes (except on the exact
//!    reload tick; on CGB/AGB, changing `NRx4[2:0]` from `7` to `< 7` on the tick
//!    of reload steps the index back — `single-source (SameBoy)` \[1]
//!    `Core/apu.c:1881–1893`). Triggering preserves the low 1 MHz alignment bit
//!    (`lf_div`); retriggering while already active starts 2 APU ticks (2 MHz)
//!    earlier than triggering from inactive (`single-source (SameBoy)` \[1]
//!    `Core/apu.c:1901–1932`).
//! 3. **DMG inactive duty clock.** On pre-CGB models, length or sweep expiry gates
//!    the channel output off without stopping the frequency/duty divider; the
//!    duty output latch (`DUWO`/`DOME`) updates only on frequency clocks until
//!    DAC-off or APU-off, while volume writes still apply immediately against the
//!    latched duty bit (`single-source (SameBoy)` \[1] `Core/apu.c:445–456,974–1007`,
//!    [U-2037]).
//! 4. **Frequency sweep (`NR10`) — core contract.** `NR10` holds pace `P = [6:4]`
//!    (in 128 Hz ticks; `0` reloads as `8`), direction `D = [3]` (`0` = add /
//!    raise pitch, `1` = subtract / lower pitch), and shift `S = [2:0]`. Internal
//!    state comprises an 11-bit shadow period register, a 3-bit sweep countdown,
//!    a sweep-enabled flag, and a negate-used flag (`consensus` \[1]\[2]\[4]\[5]\[6]):
//!    - **On trigger (`NR14.7 = 1`):** copy `NR13`/`NR14` period into shadow;
//!      reload sweep timer from `P` (`0 -> 8`); clear negate-used flag; set
//!      sweep-enabled iff `P != 0 || S != 0`. If `S != 0`, immediately run
//!      frequency calculation (`new = shadow ± (shadow >> S)`) and overflow check
//!      (`new > 2047` in addition mode disables CH1 immediately) **without**
//!      writing `new` back to shadow or `NR13`/`NR14`.
//!    - **On 128 Hz sweep clock (steps 2 and 6):** decrement sweep timer; on
//!      reaching 0, reload from `P` (`0 -> 8`). If sweep-enabled and `P != 0`:
//!      compute `new = shadow ± (shadow >> S)` and check overflow (`> 2047`
//!      disables CH1). If `new <= 2047` and `S != 0`, write `new` to both shadow
//!      and `NR13`/`NR14`, then **immediately run a second calculation and
//!      overflow check** using the updated shadow (without writing the second
//!      result back; `> 2047` disables CH1).
//!    - **Subtraction never underflows:** `shadow - (shadow >> S) >= 0`, so
//!      subtraction mode never disables CH1 via overflow (`consensus` \[1]\[2]).
//!    - **Negate-to-positive quirk:** clearing `NR10.3` (`1 -> 0`) after at least
//!      one sweep calculation has used subtraction mode since the last trigger
//!      **immediately disables CH1** (`consensus` \[1]\[2]\[4]\[5]\[6],
//!      `Core/apu.c:1828–1837`, `src/Audio_details.md:209`). In `SameBoy`'s circuit
//!      model, this arises from storing the 1's-complement addend (`^ $7FF`) and
//!      re-evaluating overflow when `NR10.3` clears.
//!    - **External `NR13`/`NR14` writes during sweep:** alter the live divider
//!      reload, not the sweep shadow register; the next sweep writeback overwrites
//!      `NR13`/`NR14` from shadow (`consensus` \[2]\[4]).
//! 5. **Sweep 1 MHz shift-add pipeline and `NR10` glitches.** Real hardware
//!    computes `shadow >> S` iteratively at 1 MHz rather than instantaneously.
//!    `SameBoy` models the countdown, reload-timer delay, restart hold window, and
//!    mid-calculation `NR10` write glitches (pausing when `S` becomes 0, CGB-0..C
//!    double-speed countdown corruption, and zombie-stepping; `single-source
//!    (SameBoy)` \[1] `Core/apu.c:648–695,944–973,1311–1378`, `sm83_cpu.c:309–317`,
//!    [U-2031]).
//!
//! ## 3. Channel 2 — pulse (`$FF16–$FF19`)
//!
//! Identical to CH1 in duty patterns, 1 MHz divider, trigger alignment, DMG
//! inactive clocking, envelope and length counter, except it has no frequency
//! sweep unit (`$FF15` is unused and reads `$FF`; `consensus` \[1]\[2]\[4]\[5]\[6]).
//! On CGB-D and CGB-E, both CH1 and CH2 exhibit a phantom duty-step increment on
//! trigger when `NRx4` bit 2 is `0` and bit 10 of the current countdown is `0`,
//! unsuppressing the first sample (`single-source (SameBoy)` \[1]
//! `Core/apu.c:1901–1925`, [U-2036]).
//!
//! ## 4. Channel 3 — programmable wave (`$FF1A–$FF1E`, `$FF30–$FF3F`)
//!
//! 1. **Wave RAM and playback order.** 16 bytes (`$FF30–$FF3F`) hold 32 4-bit
//!    samples, played high nibble first (`sample 0 = byte[0] >> 4`, `sample 1 =
//!    byte[0] & $F`, ..., `sample 31 = byte[15] & $F`). The period divider is
//!    clocked at **2,097,152 Hz** (every 1 APU tick = 8 scheduler ticks) with
//!    period `(2048 - X)` APU ticks, giving sample rate `2,097,152 / (2048 - X) Hz`
//!    and waveform frequency `65,536 / (2048 - X) Hz` (`consensus`
//!    \[1]\[2]\[4]\[5]\[6]).
//! 2. **DAC enable and digital volume shift.** `NR30.7` directly enables CH3's
//!    DAC; clearing it immediately disables CH3 (`consensus`). `NR32[6:5]` shifts
//!    the 4-bit digital sample right before DAC conversion (`consensus`
//!    \[1]\[2]\[4]\[5]\[6]):
//!
//!    ```text
//!    NR32[6:5]   Level   Digital shift (4-bit sample)
//!    00          0%      Mute (shift right 4 -> 0)
//!    01          100%    Shift right 0 (unchanged)
//!    10          50%     Shift right 1
//!    11          25%     Shift right 2
//!    ```
//!
//!    (Native AGB adds `SOUND3CNT_H` bit 15 = force 75%, see `#462` section.)
//!    Because shifting operates digitally before the DAC, changing `NR32` shifts
//!    the DC mean of the signal (smoothed over time by the HPF) \[2].
//! 3. **Trigger delay and unrefilled sample buffer.** Triggering (`NR34.7 = 1`)
//!    sets `sample_index = 0` and loads the divider with `(2048 - X) + 3` APU ticks
//!    (6 T-cycles extra startup delay; `consensus` \[1]\[4]\[5], `Core/apu.c:2049`,
//!    `channel3.cpp:74`, `src/gb/audio.c:383`; ares uses `+2`, §12). Trigger does
//!    **not** reload the 1-byte sample buffer: CH3 outputs the upper nibble of the
//!    previously fetched byte (zero after APU power-on) until the first divider
//!    expiry increments `sample_index` to `1` and fetches byte 0's lower nibble,
//!    skipping sample 0 on the first pass (`consensus` \[1]\[2]\[4]). Mid-period
//!    `NR33`/`NR34` writes take effect at the next sample fetch (`consensus`).
//! 4. **Wave RAM access while CH3 is active vs inactive.** When CH3 is inactive
//!    (even if `NR30.7 = 1`), CPU reads and writes access `$FF30–$FF3F` normally
//!    on every model (`consensus` \[1]\[2]). While CH3 is **active**:
//!    - **DMG / MGB / SGB / SGB2:** CPU access hits the byte CH3 is currently
//!      fetching (`sample_index >> 1`) **only** on the exact 2 MHz APU cycle that
//!      CH3 reads Wave RAM; on all other cycles, reads return `$FF` and writes are
//!      ignored (`consensus` \[1]\[2]\[4]\[5]\[6]).
//!    - **CGB (0–E):** CPU reads and writes always redirect to the byte CH3 is
//!      currently playing (`sample_index >> 1`), regardless of the addressed
//!      offset or cycle (`consensus` \[1]\[2]\[4]\[5]\[6]).
//!    - **AGB (GB/GBC mode):** CPU reads return `$FF` and writes are ignored for
//!      all of `$FF30–$FF3F` while CH3 is active (`consensus` \[1]\[2],
//!      `Core/apu.c:1302–1304,1742–1744`, `src/Audio_Registers.md:381`; mGBA
//!      erroneously reuses CGB behavior in GB-on-AGB mode, §12).
//!    - **AGB (native GBA mode):** two 16-byte banks; CPU always accesses the
//!      non-playing bank freely without lockout (see `#462` section).
//! 5. **DMG/MGB Wave RAM corruption on retrigger.** On pre-CGB models only (never
//!    on CGB or AGB), retriggering CH3 while active on the 2 MHz cycle immediately
//!    before a sample fetch (`sample_countdown == 0`) corrupts Wave RAM. Let
//!    `offset = ((sample_index + 1) >> 1) & $F`:
//!    - On DMG when `offset < 4`: `wave[0] = wave[offset]` (`consensus`
//!      \[1]\[2]\[4]\[5]\[6]).
//!    - On DMG when `offset >= 4`, and on MGB for all `offset`: `SameBoy` first
//!      overwrites `wave[base]` (`base = offset & !3`) with the bitwise majority
//!      `(a & b) | (a & c) | (b & c)` of `a = wave[0]`, `b = wave[base]`,
//!      `c = wave[offset]`, then copies the 4-byte aligned block `wave[base..base+4]`
//!      to `wave[0..4]` (`single-source (SameBoy)` \[1] `Core/apu.c:2010–2039`,
//!      `hw-measured` on DMG and MGB; Pan Docs, Gambatte, mGBA and ares perform
//!      a plain 4-byte copy without mutating `wave[base]`, [U-2033]).
//! 6. **Pulsed-inactive fetch and AGB length-expiry latch.** `SameBoy` models
//!    continued wave-bus fetches while CH3 is inactive after being pulsed with
//!    DAC on (`$FF` on DMG, `wave[address_bus & $F]` on CGB; `Core/apu.c:892–901,
//!    1024–1040`) and an AGB length-expiry sample-byte latch at countdown 0 or 9
//!    (`Core/apu.c:761–775`) (`single-source (SameBoy)`, [U-2037]).
//!
//! ## 5. Channel 4 — noise (`$FF20–$FF23`)
//!
//! 1. **Clock prescaler and divisor codes.** `NR43` encodes clock shift
//!    `S = [7:4]` (`0..=15`), LFSR width `W = [3]` (`0` = 15-bit, `1` = 7-bit),
//!    and divisor code `R = [2:0]` (`0..=7`). The base divisor treats `R = 0` as
//!    `0.5` (`r = 0.5` if `R == 0`, else `r = R`), clocking a 14-bit counter
//!    (`0..=$3FFF`) every `2` APU ticks (`R = 0`) or `4 * R` APU ticks (`R = 1..7`)
//!    at 2 MHz. Rising edges on bit `S` of this 14-bit counter clock the LFSR at
//!    nominal rate `262,144 / (r * 2^S) Hz`, period `8 * r * 2^S` APU ticks at
//!    2 MHz (`64 * r * 2^S` scheduler ticks) (`consensus` \[1]\[2]\[4]\[5]\[6]).
//! 2. **Clock shift 14 and 15.** Because the internal counter is 14 bits wide
//!    (bits 0..13), `S = 14` or `S = 15` selects a bit that never transitions, so
//!    the LFSR receives **no clocks** (`consensus` \[1]\[2]\[4]\[6],
//!    `Core/apu.c:1053–1056`, `channel4.cpp:50,79`, `noise.cpp:13`; mGBA
//!    `src/gb/audio.c:663–665` omits this check and keeps clocking, §12).
//! 3. **15-bit and 7-bit LFSR and lock-up.** In the hardware-polarity XNOR
//!    representation (`Core/apu.c:854–889`, `src/Audio_details.md:184–199`,
//!    `consensus` \[1]\[2]\[5]):
//!    - Trigger initializes the 15-bit LFSR to `0`.
//!    - On each clock, compute feedback `fb = !(bit0 ^ bit1)`, shift right by 1,
//!      write `fb` into bit 14, and in 7-bit mode (`W = 1`) **also** overwrite bit
//!      6 with `fb` (whether 0 or 1).
//!    - Digital output is `current_volume` when `bit0 == 1`, else `0`.
//!    - *(Note: Gambatte and ares use the bit-complemented XOR representation
//!      initialized to `$7FFF` with output high when `bit0 == 0`; the steady-state
//!      sequences are identical.)*
//!    - **Lock-up:** switching from 15-bit to 7-bit mode while bits 6..0 are all
//!      `1` (in XNOR polarity) causes `fb` to stay `1` forever, holding the output
//!      at constant DC (audible silence after HPF) until retriggered (`consensus`
//!      \[1]\[2]).
//! 4. **DMG feedback latch, alignment and `NR43` glitches.** `SameBoy` models
//!    three hardware-observed behaviors (`single-source (SameBoy)` \[1], [U-2034]):
//!    - On pre-CGB models, the feedback bit latches on the **falling** edge of
//!      counter bit `S` while the shift stages advance on the **rising** edge;
//!      trigger clears the latch to `0` (`Core/apu.c:881–889,1059–1069`).
//!    - Trigger timing depends on the 512 kHz alignment phase (`Core/apu.c:1218–1390`,
//!      including a 6-tick delayed start on DMG and an empirical `$0055` LFSR seed
//!      on active `R = 0` retrigger at `alignment & 3 == 3`).
//!    - Writing `NR43` mid-playback with a new shift `S` can glitch the clock
//!      multiplexer and step or corrupt the LFSR in revision-specific ways across
//!      DMG/CGB-0..C (via `$FF` intermediate writes), CGB-D, CGB-E, and AGB
//!      (`Core/apu.c:1395–1718`).
//!
//! ## 6. Volume envelope and "zombie mode" (`NR12`, `NR22`, `NR42`)
//!
//! 1. **Normal operation.** Bits 7..4 store the 4-bit initial volume (readable;
//!    not mutated by envelope steps), bit 3 sets direction (`0` = down, `1` = up),
//!    and bits 2..0 set pace `P` (`0` = envelope disabled; internal 3-bit timer
//!    treats `0` as `8` ticks at 64 Hz; `consensus` \[1]\[2]\[4]\[5]\[6]). On
//!    trigger, `current_volume` reloads from bits 7..4, the timer reloads from
//!    `P`, and the envelope lock clears. When clocked at 64 Hz (step 7) with
//!    `P != 0` and unlocked, volume increments or decrements by 1; reaching `0`
//!    (down) or `15` (up) locks the envelope without disabling the channel
//!    (`consensus`). Triggering when the next frame-sequencer step will clock
//!    the envelope adds 1 to the initial envelope countdown (`consensus` \[1]\[2]\[4]).
//!    On CGB-D and CGB-E in double speed, the envelope tick is delayed by 4
//!    T-cycles (`single-source (SameBoy)` \[1] `Core/apu.c:732–745`,
//!    `Core/timing.c:304–306`, [U-2036]).
//! 2. **"Zombie mode" (`NRx2` write while active).** Writing `NRx2` with
//!    `(val & $F8) != 0` while the channel is active mutates `current_volume`
//!    modulo 16 without retriggering. In `SameBoy`'s circuit model (`Core/apu.c:465–534`,
//!    `single-source (SameBoy)`, [U-2032]):
//!    - On **CGB-D, CGB-E, and AGB**: a single transition evaluates
//!      `(old_val -> new_val)` against the envelope clock/lock flip-flop: if
//!      `clock` is high, `countdown` reloads from `new_val & 7`; stepping occurs
//!      if unlocked and either `(old_pace == 0 && new_pace != 0)` or
//!      `(old_low4 == 8 && new_low4 == 8)`; flipping direction inverts volume
//!      (`vol ^= $F` or `($E - vol) & $F` when switching to up, `($10 - vol) & $F`
//!      when switching to down; switching to up suppresses the step); otherwise
//!      step adds or subtracts 1 mod 16.
//!    - On **DMG, MGB, SGB, and CGB-0 through CGB-C**: the same transition runs
//!      **twice**, first `(old_val -> $FF)` and then `($FF -> new_val)` to model
//!      the pre-CGB-D bus-precharge glitch. Pre-CGB `$x0` writes can be
//!      non-deterministic on real silicon, whereas writing `$x8` (pace 0, up)
//!      deterministically increments volume by 1 mod 16 on every model
//!      (`consensus` \[1]\[2]).
//!    - Pan Docs and Gambatte describe a simplified CGB-02/04 formula; mGBA uses
//!      a coarse DMG/CGB split; ares omits zombie mode (§12).
//!
//! ## 7. Length counters and extra clocking (`NRx1`, `NRx4.6`)
//!
//! 1. **Widths and reload.** CH1, CH2 and CH4 have 6-bit counters (`length =
//!    64 - (NRx1 & $3F)`); CH3 has an 8-bit counter (`length = 256 - NR31`).
//!    Writing `NRx1` loads the counter immediately whether or not the channel is
//!    active (`consensus` \[1]\[2]\[4]\[5]\[6]). When `NRx4.6 = 1`, steps 0, 2,
//!    4 and 6 decrement `length`; reaching 0 disables the channel (`consensus`).
//! 2. **Extra length clock on enable.** On a write to `NRx4` when the next
//!    frame-sequencer step will **not** clock length (i.e. inside an odd-next
//!    half-period, steps 1, 3, 5 or 7 pending):
//!    - If length enable transitions `0 -> 1` and `length > 0`, `length` is
//!      immediately decremented by 1. If it reaches 0 and trigger (`NRx4.7`) is
//!      clear, the channel is disabled (`consensus` \[1]\[2]\[4]\[5]\[6]).
//!    - **CGB-0 through CGB-B quirk:** on CH1, CH2 and CH3, if length enable was
//!      previously `0`, **any** write to `NR14`/`NR24`/`NR34` (even with bit 6 = 0)
//!      triggers this extra decrement (`single-source (SameBoy)` \[1]
//!      `Core/apu.c:1960,2056`; Pan Docs `src/Audio_details.md:201–204` notes this
//!      breaks *Prehistorik Man* on early CGB revisions).
//! 3. **Trigger from `length == 0`.** Triggering while `length == 0` reloads
//!    `length` to its maximum (`64` for CH1/CH2/CH4, `256` for CH3). If length
//!    enable is `1` on that trigger write and the next frame-sequencer step does
//!    not clock length, the newly reloaded counter is immediately decremented to
//!    `63` (or `255`) (`consensus` \[1]\[2]\[4]\[5]\[6]).
//!
//! ## 8. APU power off / on (`NR52` bit 7)
//!
//! 1. **Power off (`NR52.7: 1 -> 0`).** Immediately clears all sound registers
//!    `$FF10–$FF25` to `0`, disables all four channels (`NR52[3:0] = 0`), resets
//!    CH1/CH2 duty step indices to `0`, clears CH3's sample buffer to `0`, and
//!    resets the frame sequencer divider (`consensus` \[1]\[2]\[4]\[5]\[6]).
//!    - **Wave RAM (`$FF30–$FF3F`) survives** untouched and remains freely
//!      readable and writable while powered off (`consensus`).
//!    - **Length counters:** on **DMG / MGB / SGB / SGB2**, length counters
//!      **survive** power-off, and writes to `NR11`/`NR21`/`NR31`/`NR41` while
//!      powered off still load length (with `NR11`/`NR21` duty bits 7..6 ignored
//!      and kept 0). On **CGB and AGB**, length counters are **cleared to 0** on
//!      power-off and `NRx1` writes are ignored while powered off (`consensus`
//!      \[1]\[2]\[4]\[5]\[6]).
//!    - All other writes to `$FF10–$FF25` while powered off are ignored; reads
//!      return `0 | read_mask` (`NR52` reads `$70`) (`consensus`).
//! 2. **Power on (`NR52.7: 0 -> 1`).** Enables register writes and initializes
//!    the frame sequencer so step 0 is next (subject to the §1.3 skip-first-edge
//!    glitch when the tapped DIV bit is high). Bits `3..0` of `NR52` are
//!    read-only channel-active flags; writes to bits `6..0` have no effect
//!    (`consensus`).
//! 3. **Cold power-on Wave RAM.** CGB-A..E and AGB boot ROMs initialize Wave RAM;
//!    CGB-0 leaves Wave RAM zeroed (`single-source (SameBoy)` \[1]
//!    `Core/gb.c:1582–1618`, Pan Docs `src/Power_Up_Sequence.md:130–132`). DMG
//!    and MGB power on with noisy alternating patterns (`$FF`/`$00`-biased).
//!    Because `top-gb-apu` is deterministic (no RNG inside `top-core`), the host
//!    supplies initial Wave RAM explicitly on construction (Cross-plan contract §1).
//!
//! ## 9. DACs, `NR50`/`NR51` mixing, `VIN`, and high-pass filter
//!
//! 1. **DAC enable conditions.** CH1, CH2 and CH4 DACs are enabled iff
//!    `(NRx2 & $F8) != 0`; CH3's DAC is enabled iff `(NR30 & $80) != 0`. Turning
//!    a DAC off immediately disables its channel, and triggering a channel whose
//!    DAC is off does not activate it (`consensus` \[1]\[2]\[4]\[5]\[6]).
//! 2. **Digital-to-analog transfer and polarity.** On DMG, MGB, SGB and CGB,
//!    each enabled DAC maps digital `v` in `0..=15` with **inverted polarity**
//!    to signed bipolar output `15 - 2 * v` (`+15` at digital `0`, `-15` at
//!    digital `15`, normalized to `+1.0 .. -1.0`; `consensus` \[1]\[2]\[4]). An
//!    inactive channel with an enabled DAC therefore outputs digital `0` = analog
//!    `+1.0` (DC pedestal). When a DAC is disabled, its output decays toward
//!    analog `0` (midpoint, equivalent to digital `7.5`). On DMG/MGB/SGB, when
//!    **all four DACs are off**, the master mixer disconnects from the coupling
//!    capacitor, holding its charge rather than discharging to zero (`single-source
//!    (SameBoy)` \[1] `Core/apu.c:309–370`, [U-2035]); on CGB the mixer remains
//!    connected. Per-step analog non-linearity and exact RC attack/decay curves
//!    are uncalibrated ([U-2035]).
//! 3. **AGB digital mixer polarity (GB-host mode).** AGB has no per-channel
//!    analog DACs: all four channels mix digitally regardless of DAC bits, an
//!    unrouted `NR51` channel contributes silence value `0` (except CH3 = `14`),
//!    **CH3's digital sample is bitwise-inverted** (`v ^ $F`), and active CH1,
//!    CH2 and CH4 add a volume-dependent digital DC bias (`single-source
//!    (SameBoy)` \[1] `Core/apu.c:139–218`, Pan Docs `src/Audio_details.md:199–207`).
//! 4. **`NR50` master volume and `NR51` stereo panning.** `NR51` independently
//!    gates CH1..CH4 into Left (`[7:4]`) and Right (`[3:0]`). `NR50` scales the
//!    summed Left (`[6:4]`) and Right (`[2:0]`) channels by `(vol + 1)` in
//!    `1..=8`: volume `0` is 1/8 gain and **never mutes** (`consensus`
//!    \[1]\[2]\[4]\[5]\[6]).
//! 5. **`VIN` external cartridge input.** `NR50` bit 7 (`VIN Left`) and bit 3
//!    (`VIN Right`) gate analog audio from cartridge pin 31 into the Left/Right
//!    mixers before `NR50` volume scaling (`consensus` \[2]). No licensed title
//!    uses `VIN`, and the GBA `SoC` omits it. `top-gb-apu` stores and reads back
//!    `NR50[7]` and `NR50[3]` faithfully and accepts an optional signed integer
//!    `vin: [i16; 2]` stem input (defaulting to `[0, 0]`; always ignored on AGB
//!    variants).
//! 6. **High-pass filter: machine vs presentation (ADR-0005 §4 \[9]).**
//!    Physical consoles AC-couple Left and Right after `NR50` (Pan Docs reports
//!    a steeper HPF on AGB than CGB and steeper on CGB than DMG, citing pole
//!    factors `0.999958` for DMG and `0.998943` for MGB/CGB at `4,194,304 Hz`,
//!    while `SameBoy` uses `0.999958^(clock / rate)` across models; [U-2035]).
//!    Tower of Power draws a strict boundary:
//!    - **Machine state (`top-gb-apu`):** pure integer digital channel levels
//!      (`0..=15`), DAC enable flags, `NR50`/`NR51` routing, and pre-HPF integer
//!      bipolar stereo levels (including DMG all-DACs-off disconnect flag and AGB
//!      inverted-CH3 digital polarity). Zero floats; zero board EQ.
//!    - **Canonical 48 kHz integer mixer (`top-audio`, machine-state per ADR-0005
//!      §4):** deterministic fixed-point integer rate conversion + a single pinned
//!      integer first-order DC-blocking HPF (anchored to the DMG `0.999958` pole
//!      at `4,194,304 Hz`, holding state when all DMG DACs disconnect) whose
//!      integer accumulator is saved in the mixer savestate chunk so canonical
//!      48 kHz PCM digests are bit-exact across hosts, splits and restores.
//!    - **Host presentation (`top-enhance` / frontend, outside canonical digest):**
//!      per-model analog EQ / steeper CGB & AGB HPF curves, speaker mono fold,
//!      DAC smoothstep discharge curves, power-rail/LCD/HALT interference noise,
//!      user HPF bypass / DC-offset-only modes, and per-stem debug mutes.
//!
//! ## 10. `PCM12` (`$FF76`), `PCM34` (`$FF77`), and model/revision matrix
//!
//! On CGB and AGB-GB, `PCM12` (`$FF76`) returns `(ch2 << 4) | ch1` and `PCM34`
//! (`$FF77`) returns `(ch4 << 4) | ch3`, where each nibble is that channel's
//! current 4-bit digital output (or `0` if the channel is inactive) (`consensus`
//! \[1]\[2]\[5]\[6]). On CGB-0 through CGB-C, reading `PCM12`/`PCM34` on the
//! exact cycle a channel updates (double-speed envelope ticks, or square/noise
//! transitions from 0) ANDs the returned byte with a transient glitch mask
//! (`single-source (SameBoy)` \[1] `Core/memory.c:637–646`, `Core/apu.c:544–595,
//! 991–993,1072–1074`, [U-2036]).
//!
//! ```text
//! Behaviour / feature        DMG-B      MGB/SGB2   CGB-0     CGB-A/B   CGB-C     CGB-D/E   AGB-GB    AGB-Native
//! Length survives NR52 off   yes        yes        no        no        no        no        no        no
//! NRx1 writable while off    yes (len)  yes (len)  no        no        no        no        no        no
//! Extra len clk bit6=0       no         no         yes(1-3)  yes(1-3)  no        no        no        no (TBD)
//! Wave RAM while CH3 on      same-cyc   same-cyc   cur-byte  cur-byte  cur-byte  cur-byte  $FF/ign   free(!bank)
//! Wave RAM retrigger bug     yes(maj>=4)yes(maj)   no        no        no        no        no        no
//! Wave RAM size              16 B       16 B       16 B      16 B      16 B      16 B      16 B      2 x 16 B
//! CH3 75% volume bit         no         no         no        no        no        no        no        yes
//! Zombie NRx2 double-$FF     yes        yes        yes       yes       yes       no        no        no (U-2038)
//! CGB-D/E phantom duty step  no         no         no        no        no        yes       no        no
//! DS 4T delayed envelope     —          —          no        no        no        yes       no        —
//! PCM12 / PCM34 ($FF76/77)   $FF        $FF        glitched  glitched  glitched  clean     clean     unmapped
//! Analog per-ch DACs / VIN   yes / yes  yes / yes  yes / yes yes / yes yes / yes yes / yes no / no   no / no
//! CH3 digital polarity       normal     normal     normal    normal    normal    normal    inverted  normal
//! APU clock during STOP      stopped    stopped    running   running   running   running   running   —
//! Unused reg readback bits   1          1          1         1         1         1         1         0
//! ```
//!
//! ## 11. Output rate, integer stems, and exact rational path to 48 kHz
//!
//! Both M-GB (`DomainId::Gb`) and M-GBA (`DomainId::Gba`) run on an exact
//! `16,777,216 Hz` (`2^24 Hz`) scheduler grid (Cross-plan contract §4). One APU step (`2,097,152 Hz`)
//! is exactly **8 scheduler ticks**. One canonical `48,000 Hz` stereo output
//! period is the irreducible exact rational:
//!
//! ```text
//! 16,777,216 / 48,000  =  131,072 / 375  scheduler ticks  (349 + 197/375 ticks)
//!  2,097,152 / 48,000  =   16,384 / 375  APU ticks        ( 43 + 259/375 APU ticks)
//! ```
//!
//! Output sample `n` lands at `grid_tick(n, 16_777_216) = floor(n * 131_072 / 375)`
//! using `u128` integer arithmetic (`top_audio::grid_tick` \[9], zero floats).
//!
//! **Stem contract into `top-audio`.** `top-gb-apu` never resamples to 48 kHz
//! itself and never uses floating-point math. Instead, it emits piecewise-constant
//! integer spans `(duration_apu_ticks, PsgStems)` carrying:
//! - per-channel 4-bit digital outputs `[u8; 4]` (CH1..CH4),
//! - per-channel DAC-enable mask (`u8`, bits `0..3`) and active mask (`u8`, bits `0..3`),
//! - `NR51` routing mask and `NR50` left/right volumes (`1..=8`), and
//! - signed integer pre-HPF Left/Right channel contributions (`[[i16; 2]; 4]`
//!   plus optional `VIN` `[i16; 2]`).
//!
//! `top-audio`'s GB board mixer integrates each span's exact area across the
//! `[grid_tick(n - 1), grid_tick(n))` interval in `i64` (preserving per-channel
//! stem areas for `Inspect` muting and visualization, analogous to
//! `top_audio::PsgMixer` / `StemHistory`), applies the pinned fixed-point integer
//! HPF, and saturates once to canonical `[i16; 2]` `PcmBatch` frames at `48,000 Hz`
//! (ADR-0005 §4 \[9]). Any run split, rewind, or save/load preserves the exact
//! tick frontier, partial stem areas, and integer HPF accumulator state.
//!
//! ## 12. Emulator divergence summary
//!
//! Where accurate references disagree on M-GB behavior, **`SameBoy`** (`ea667ad7`)
//! is the contract (`single-source (SameBoy)`) per `docs/process/CLEAN-ROOM.md`:
//!
//! ```text
//! Area                     SameBoy (contract)          Gambatte              mGBA                  ares
//! DIV-APU frame sequencer  Coupled to DIV bit 12/13    Free-running 512 Hz   Coupled to DIV        Free-running 512 Hz
//! Power-on skip 1st edge   Yes (DIV bit high)          No                    Yes (DIV bit high)    No
//! Duty table phase         00000001 / 10000001 / ...   Matches SameBoy       Matches SameBoy       Shifted by 1 step
//! CH1 sweep calculation    1 MHz shift-add + glitches  Instantaneous         Instantaneous         Instantaneous
//! Envelope zombie mode     Circuit + <=CGB-C $FF dbl   CGB-02/04 formula     Coarse DMG/CGB split  Not implemented
//! CGB<=B extra len bit6=0  Yes (CH1-CH3)               No                    No                    No
//! DMG wave retrigger bug   Majority on src + 4B copy   Plain copy            Plain copy            Plain copy
//! CH3 trigger delay        +3 APU ticks (6 T)          +3 APU ticks          +3 APU ticks          +2 APU ticks
//! CH4 shift 14/15 freeze   Yes (14-bit counter)        Yes                   No (keeps clocking)   Yes
//! CH4 NR43 write glitches  Per-rev tables + DMG JOTO   No                    No                    No
//! PCM12 / PCM34            CGB<=C glitch, D/E/AGB ok   Not implemented       Clean on CGB/AGB      Clean on CGB
//! GB-on-AGB audio          Digital, inv CH3, $FF wave  Not modelled          Uses GB_AUDIO_CGB     Not modelled
//! ```
//!
//! ## 13. Hardware test ROM witnesses (`corpus/testroms/gb.sha1`)
//!
//! All SHA-1 hashes below come from the pinned `game-boy-test-roms-v7.0` bundle
//! (archive SHA-1 `6d8ddb9f96bafb8c83a09edb91d3f182271905ac`, `corpus/testroms/gb.sha1`
//! \[8]). Built-in expectations are `single-source (test author)` until backed by
//! a published hardware log. ROM bytes are never committed.
//!
//! ### 13.1 Blargg `dmg_sound` and `cgb_sound`
//!
//! ```text
//! SHA-1                                     Suite / ROM                                  Expected pass
//! 8d77bf6181566ac0027297b859047bc2bd8e37d5  blargg/dmg_sound/dmg_sound.gb                DMG, MGB
//! 6ed3a46bbd3c49fa47b16fd760c290c15aafb427  blargg/dmg_sound/rom_singles/01-registers    DMG, MGB
//! 5c878e14bc2248481b543907a6a2fd4027c5aa48  blargg/dmg_sound/rom_singles/02-len ctr      DMG, MGB
//! 5da01e50f1a9183bb5159aa536a9cf652b0f04db  blargg/dmg_sound/rom_singles/03-trigger      DMG, MGB
//! 56aea136101380d0ff01751f17b023fe94d2274c  blargg/dmg_sound/rom_singles/04-sweep        DMG, MGB
//! 8b888fc12782589892e65ec1f90ead7a2109ef7b  blargg/dmg_sound/rom_singles/05-sweep det.   DMG, MGB
//! 88e6e30ae13bd5fd60b32d3400b3f93b29d62523  blargg/dmg_sound/rom_singles/06-ovf trig     DMG, MGB
//! 4e6c188a31b5b54a01e0318797ef8f405d6a86a1  blargg/dmg_sound/rom_singles/07-len swp syn  DMG, MGB
//! d627255a93155cf71941a9925d657471a5105b94  blargg/dmg_sound/rom_singles/08-len pwr      DMG, MGB (fails CGB)
//! 49933e2331ae4411ca58d7fbd8898d9463cbb1f9  blargg/dmg_sound/rom_singles/09-wave rd on   DMG, MGB (fails CGB)
//! 76f231c68d2a8faa642cc8ef2d02e61b3e6e74c8  blargg/dmg_sound/rom_singles/10-wave tr on   DMG (plain/maj, U-2033)
//! eaf8b054d6164c9ad92b3ea43cd2b24b93cdfc70  blargg/dmg_sound/rom_singles/11-regs pwr     DMG, MGB (fails CGB)
//! 5a977450b465fe996fa987364d37ac7712c2a399  blargg/dmg_sound/rom_singles/12-wave wr on   DMG, MGB (fails CGB)
//! 6a179c9b19e65cfa69209147e7de3fb8f59ad741  blargg/cgb_sound/cgb_sound.gb                CGB-C/D/E (rev note*)
//! c13ec7731a2a381240f1f5fa0523d217c3801313  blargg/cgb_sound/rom_singles/01-registers    CGB (all), AGB-GB
//! 78d0b7b0dc71eb4e350aa2e36019e3277ccc465c  blargg/cgb_sound/rom_singles/02-len ctr      CGB-C/D/E, AGB-GB
//! 7fa977f7d8228595dfc957fca1e04bc9f1e37e9d  blargg/cgb_sound/rom_singles/03-trigger      CGB-C/D/E, AGB-GB
//! 81ea53bf9dbdbd86abb0938496ecc66882fd57fd  blargg/cgb_sound/rom_singles/04-sweep        CGB (all), AGB-GB
//! 525d9c3927b007af7e4ac41a710719ba7069a39b  blargg/cgb_sound/rom_singles/05-sweep det.   CGB (all), AGB-GB
//! 0d56dcbb3fd8b584e4dd2579ac4b679558209c19  blargg/cgb_sound/rom_singles/06-ovf trig     CGB (all), AGB-GB
//! a1a84d8456e48b49a88b1c808924c35187179401  blargg/cgb_sound/rom_singles/07-len swp syn  CGB (all), AGB-GB
//! 3f355df0aca4d37320108ac7bb23bcd5b317110e  blargg/cgb_sound/rom_singles/08-len pwr      CGB (all), AGB-GB
//! c19b7765ccd52ec2d81767ab18e8351b01cadbcd  blargg/cgb_sound/rom_singles/09-wave rd on   CGB (all; fails AGB)
//! 1ec56887b1f3c7680a43a615382f56773e443e8a  blargg/cgb_sound/rom_singles/10-wave tr on   CGB (all), AGB-GB
//! a1afa3d5d0d658a17ca3a86b8f899618a23825c1  blargg/cgb_sound/rom_singles/11-regs pwr     CGB (all), AGB-GB
//! 16caae23ffe0fe52511da0043179d67a4bf6f852  blargg/cgb_sound/rom_singles/12-wave         CGB (all; fails AGB)
//! ```
//!
//! `*` CGB-0/A/B diverge from `cgb_sound` tests 02/03 on extra-length-clocking
//! with bit 6 clear (§7.2); AGB-GB diverges on tests 09/12 because Wave RAM
//! returns `$FF` / ignores writes while CH3 is active (§4.4).
//!
//! ### 13.2 `SameSuite` `apu/` (requires `PCM12`/`PCM34` — CGB & AGB-GB)
//!
//! ```text
//! SHA-1                                     SameSuite ROM (same-suite/apu/...)                   Target models
//! c8acb18c808f75686f50e381613aa1d7202e9985  div_trigger_volume_10.gb                             CGB, AGB-GB
//! 87f9313b64743294becd81942370fe1f235b3054  div_write_trigger.gb                                 CGB, AGB-GB
//! 718aecfb98352165304a53db1085e7ee7665e409  div_write_trigger_10.gb                              CGB, AGB-GB
//! aa3b65ca810718d56023055f30a16ff7719a9232  div_write_trigger_volume.gb                          CGB, AGB-GB
//! 1e4dd5fe3b2728d34d2c32422a670dc619969c6f  div_write_trigger_volume_10.gb                       CGB, AGB-GB
//! 764a4fe3579ad23e68b7e2692b0c4865d66f36a0  channel_1/channel_1_align.gb                         CGB, AGB-GB
//! 246f9d646add45781a79909973f5bc37739749d9  channel_1/channel_1_delay.gb                         CGB, AGB-GB
//! c0f787fe4bf41ddd33352fa686631c9ef8076252  channel_1/channel_1_duty.gb                          CGB, AGB-GB
//! 75326efcc2faa578fb2bea18025849bdda4bc640  channel_1/channel_1_extra_length_clocking-cgb0B.gb   CGB-0..B
//! 8f5b24a8605dfaef44492eae43bb00b3378f0545  channel_1/channel_1_freq_change.gb                   CGB, AGB-GB
//! 5bfa82ed8a63e295173efa77a7565e95b36ff03c  channel_1/channel_1_freq_change_timing-A.gb          AGB-GB
//! cc9f6b34909b1c5c3d891bd72453eeee4e632f83  channel_1/channel_1_freq_change_timing-cgb0BC.gb     CGB-0..C
//! 43d29d125ac1e0d70ec07fd3953a470cfcc9264a  channel_1/channel_1_freq_change_timing-cgbDE.gb      CGB-D/E
//! 0b4932df04a9d01e117a6f1c83cb8fce985d0f8f  channel_1/channel_1_nrx2_glitch.gb                   CGB-D/E, AGB-GB
//! 63451251485085ae207e929e2edf6b0387bf4187  channel_1/channel_1_restart.gb                       CGB, AGB-GB
//! 17d187353f502ce6dbc39a3af0371d58c6266ba0  channel_1/channel_1_sweep.gb                         CGB, AGB-GB
//! 5b912ed7d5d6e093d90b85b8698104719c95eeb1  channel_1/channel_1_sweep_restart.gb                 CGB, AGB-GB
//! 2b47d7b270ee94646e75e5e96a6dbd9de2978bf5  channel_1/channel_1_sweep_restart_2.gb               CGB, AGB-GB
//! 5a117f33aac81889368d6dce31e924c9cc2b9399  channel_1/channel_1_volume.gb                        CGB, AGB-GB
//! 3977fe98936992aea1f246ce474f4045a718127e  channel_1/channel_1_volume_div.gb                    CGB, AGB-GB
//! cce50a17775dfd867fcea5be2b9dd1586a5b38af  channel_2/channel_2_duty.gb                          CGB, AGB-GB
//! 87c3678351db0eb7629ea9711309e7b0d2c20183  channel_2/channel_2_extra_length_clocking-cgb0B.gb   CGB-0..B
//! abe0ab87d7a5dea2d41c8b9b5ab53a2c7e12652a  channel_2/channel_2_nrx2_glitch.gb                   CGB-D/E, AGB-GB
//! 8bfd9ba052c5a8ab9d697afccb5b9751fb8991ae  channel_3/channel_3_delay.gb                         CGB, AGB-GB
//! 7137e36202f807c80dd72cb10efbc6a0fec4e07d  channel_3/channel_3_extra_length_clocking-cgb0.gb    CGB-0
//! 4ea485a5ba6d3b474c1aa5036f8bb287df67ac6d  channel_3/channel_3_extra_length_clocking-cgbB.gb    CGB-B
//! e26bced2f2f9e1beeff069c6812b197d539ef3d7  channel_3/channel_3_first_sample.gb                  CGB, AGB-GB
//! 0239f440ac0e98c4bad2b9ab2e61dbfb2cd85e43  channel_3/channel_3_freq_change_delay.gb             CGB, AGB-GB
//! 652b3ff80966dd65c806a848ca0a1622d7b3acea  channel_3/channel_3_wave_ram_dac_on_rw.gb            CGB, AGB-GB
//! be859db24a0e851ec644632d5a5cad2a41a6b759  channel_3/channel_3_wave_ram_locked_write.gb         CGB (vs AGB $FF)
//! d51ed61e649ac04eaf9c5bfa0fbb881beebd6567  channel_3/channel_3_wave_ram_sync.gb                 CGB
//! 9e2ed2eccde1ba9895c352f55161ab6ef823982c  channel_4/channel_4_delay.gb                         CGB, AGB-GB
//! 7c13bc73a5237e0e3296f28ac2fbb6067de0753f  channel_4/channel_4_extra_length_clocking-cgb0B.gb   CGB-0..B
//! eba9453051b61c890768d044a9bcf541111ad5a9  channel_4/channel_4_freq_change.gb                   CGB-E
//! 2437e2a437cd84ffa9bce2d40b7d3c80506974a6  channel_4/channel_4_lfsr.gb                          CGB, AGB-GB
//! 716e07eb3161ab387b08ba8268f7ddb2f470ac87  channel_4/channel_4_lfsr15.gb                        CGB, AGB-GB
//! 7f734dea986062e47864f4f2a016c8beb2416eb1  channel_4/channel_4_lfsr_15_7.gb                     CGB, AGB-GB
//! fec3aa7bd0b0cd258340afecdfdac57469f586d0  channel_4/channel_4_lfsr_7_15.gb                     CGB, AGB-GB
//! af92f81d3e2368bb809af347602fccda7355fdc7  channel_4/channel_4_lfsr_restart.gb                  CGB, AGB-GB
//! dfacf69965df1eba68a442cab0447398a0eee564  channel_4/channel_4_volume_div.gb                    CGB, AGB-GB
//! ```
//!
//! ### 13.3 Mooneye, AGE and Gambatte audio witnesses
//!
//! ```text
//! SHA-1                                     ROM                                                  Verifies
//! 3d07a2740ad94f3f43eb63eeb277d0473f017cdf  mooneye-test-suite/acceptance/bits/unused_hwio-GS    NRxx read masks (DMG/MGB/SGB)
//! 37b711a979dec847a36ca2df7ab33c7b89e8fcb0  mooneye-test-suite/misc/bits/unused_hwio-C           NRxx/PCM read masks (CGB)
//! b06fd724af6e6e367799f2bbb3f373b333e8ee24  mooneye-test-suite/acceptance/boot_hwio-dmgABCmgb    Post-boot NRxx (DMG/MGB)
//! 38fcc3871fcfee6ee8be6f751dde2abc214bb454  mooneye-test-suite/misc/boot_hwio-C                  Post-boot NRxx (CGB)
//! a3d1c15dfa3d13e7df188c215397607949b70ce8  mooneye-test-suite/misc/boot_regs-A                  AGB post-boot B=$01, F=$00
//! 98b3bbc4a8832ab6bdf1f43662200b041a351808  mooneye-test-suite/acceptance/div_timing             DIV counter timing
//! 995c0e6f9d2132bc5a032ad861f907e742b77680  age-test-roms/speed-switch/spsw-ch2-lc-delay-cgbBCE  Speed-switch + CH2 length
//! ```
//!
//! In addition, `corpus/testroms/gb.sha1` pins 583 hardware-verified audio-output
//! micro-tests under `gambatte/sound/` covering DMG-08 and CGB-04C duty phase,
//! sweep timing, length, envelope and wave edge alignment.
//!
//! # Cross-plan contract with M-GBA (#462)
//!
//! This section settles all four cross-plan decision points shared by M-GB (#742)
//! and M-GBA (#458) so either epic can implement without blocking on the other.
//!
//! ## 1. Shared `top-gb-apu` clock, divider, reset, register, and stem interface
//!
//! 1. **Variant enum.** `top-gb-apu` exposes a `#[repr(u8)]` POD `Variant` enum
//!    selecting silicon and host mode:
//!    - `Dmg` (DMG-B reference), `Mgb` (Pocket / Light / SGB2),
//!    - `Cgb0`, `CgbA`, `CgbB`, `CgbC`, `CgbD`, `CgbE`,
//!    - `AgbGbHost` (Game Boy / Color cartridge running on a GBA inside M-GB),
//!    - `AgbNative` (native GBA PSG block consumed by M-GBA).
//! 2. **Domain-agnostic clock and stepping.** `top-gb-apu` never accepts
//!    `top_time::DomainId` or `Time` directly; its internal unit is the exact
//!    **2,097,152 Hz APU tick** (`1 APU tick = 8 ticks` on both `DomainId::Gb`
//!    and `DomainId::Gba` at `2^24 Hz`). Hosts drive it lazily via catch-up:
//!    - `advance_apu_ticks(ticks: u64, on_span: impl FnMut(u64, PsgStems))`
//!      advances the four channels and emits piecewise-constant integer spans at
//!      every internal output transition.
//!    - `next_transition_apu_ticks(&self) -> u64` reports the ticks until the
//!      next internal channel edge so event-driven schedulers can skip idle spans.
//! 3. **Frame-sequencer edge input vs internal divider.**
//!    - **M-GB hosts** (`Dmg..AgbGbHost`) own the 16-bit `DIV` counter and push
//!      explicit `div_apu_falling_edge()` (512 Hz primary step),
//!      `div_apu_rising_edge()` (512 Hz secondary envelope reload/lock),
//!      `set_div_apu_level(high: bool)` (for §1.3 power-on skip),
//!      `set_double_speed(bool)`, and `set_stopped(bool)` hooks.
//!    - **M-GBA host** (`AgbNative`) has no SM83 `DIV` register; its 512 Hz frame
//!      sequencer runs free from `16,777,216 Hz / 32,768` (`4,096` APU ticks per
//!      falling edge, `2,048` APU ticks per half-period). M-GBA may either push
//!      the same `div_apu_rising_edge()` / `div_apu_falling_edge()` events from
//!      its scheduler or enable `AgbNative`'s built-in 12-bit divider so both
//!      hosts execute the identical frame-sequencer state machine.
//! 4. **Register access timing hooks.** Before any register read or write, the
//!    host advances `top-gb-apu` to the exact bus-effect tick (catch-up), then
//!    calls:
//!    - `read_gb_reg(&mut self, offset: u8, ctx: BusContext) -> u8` and
//!      `write_gb_reg(&mut self, offset: u8, value: u8, ctx: BusContext)` for
//!      `$10..=$3F`, plus `read_pcm12(&mut self) -> u8` and
//!      `read_pcm34(&mut self) -> u8`. `BusContext` carries minimal read-only
//!      metadata (`address_bus_low: u8`, `pc_low: u8`, `during_div_write: bool`)
//!      with no CPU/board back-reference.
//!    - For `AgbNative`, dedicated GBA register helpers map halfword/byte I/O at
//!      `$0400_0060..=$0400_0084` and `$0400_0090..=$0400_009F` onto the shared
//!      channels, expose `SOUND3CNT_L` bank/dimension bits, `SOUND3CNT_H` bit 15
//!      (75% volume), and banked Wave RAM read/write, and return GBA zero-masked
//!      unused bits (`0` instead of GB `1`).
//! 5. **Reset interface.**
//!    - `power_on(variant: Variant, initial_wave_ram: [u8; 16])` constructs a
//!      fully deterministic cold state (for `AgbNative`, both 16-byte banks start
//!      at zero unless seeded).
//!    - `hard_reset(initial_wave_ram: [u8; 16])` restores cold power-on state;
//!      soft APU power-off/on is performed through `NR52.7` / `SOUNDCNT_X.7`.
//! 6. **Stem pull and push.** Hosts can either pull `digital_outputs() -> [u8; 4]`,
//!    `dac_enabled_mask() -> u8`, `active_mask() -> u8`, and
//!    `current_stems(vin: [i16; 2]) -> PsgStems` at any tick (e.g. M-GBA sampling
//!    PSG at the active `SOUNDBIAS` PWM rate), or consume piecewise-constant
//!    spans from `advance_apu_ticks` (e.g. M-GB integrating into `top-audio`).
//!
//! ## 2. AGB variant differences: `AgbNative` vs `AgbGbHost`
//!
//! Although the same physical AGB `SoC` produces both modes, software-visible
//! registers, Wave RAM topology, and mixing differ sharply between native GBA
//! software (`AgbNative`) and GB/GBC cartridges running on GBA (`AgbGbHost`):
//!
//! ```text
//! Feature                   AgbGbHost (M-GB gb-agb)          AgbNative (M-GBA PSG)
//! Register map              $FF10-$FF3F, $FF76-$FF77         $0400_0060-$0400_0084, $0400_0090-$0400_009F
//! Unused/WO readback bits   1 (GB convention)                0 (GBA convention, consensus [5][6])
//! Wave RAM capacity         16 bytes (1 bank)                32 bytes (2 x 16-byte banks, consensus [5][6])
//! SOUND3CNT_L [6:5]         Unused (reads 1)                 Bit 6: playing bank (0/1); bit 5: dim (0=32, 1=64)
//! CPU Wave RAM access       $FF/ignored while CH3 active     Always accesses opposite bank (!bank; bank 1 when off)
//! CH3 75% volume            Not available (NR32.7 reads 1)   SOUND3CNT_H bit 15 forces 75% (sample * 3 / 4)
//! CH3 polarity              Inverted (v ^ $F, SameBoy [1])   Standard unsigned/centered digital into GBA mixer
//! Per-ch analog DACs / VIN  None (digital mix) / no VIN      None (digital mix) / no VIN
//! SOUNDCNT_H ($0400_0082)   Inaccessible to SM83             Bits [1:0] scale PSG sum: 00=25%, 01=50%, 10=100%, 11=mute (U-2650)
//! Direct Sound FIFOs A/B    Inactive                         Mixed digitally alongside scaled PSG in GBA audio layer
//! SOUNDBIAS ($0400_0088)    Inaccessible (fixed GB stage)    Adds 9-bit bias ($200 def), clamps [0,$3FF], PWM quant
//! PWM output rate           Fixed GB-mode output path        32768 Hz (9b) / 65536 (8b) / 131072 (7b) / 262144 (6b)
//! PCM12 / PCM34             Present, clean (no CGB<=C bug)   Not mapped in GBA I/O space
//! Frame sequencer clock     Host DIV bit 12/13 (512 Hz)      Free-running 16,777,216 / 32,768 = 512 Hz
//! ```
//!
//! ### Native AGB PSG details (S-GBA-SOUND, #470)
//!
//! 1. **Register readback.** The readable masks per halfword are below. The
//!    remaining bits read zero, including trigger, period and length-load
//!    fields. Wave RAM is byte-addressable, with all eight bits readable.
//!    `SOUNDCNT_X[3:0]` reports channel activity, independent of stereo routing
//!    and the instantaneous volume. Bit 7 is the only writable bit in X.
//!    APU power-off clears the channel controls and `SOUNDCNT_L`, and leaves
//!    both Wave RAM banks intact. Native addresses for `PCM12/34` are absent.
//!    Consensus \[5]\[6], native read-mask baseline \[10].
//!
//!    ```text
//!    Offset     060   062   064   068   06C   070   072   074   078   07C
//!    Read mask  007F  FFC0  4000  FFC0  4000  00E0  E000  4000  FF00  40FF
//!    ```
//!
//! 2. **Wave RAM and playback.** `SOUND3CNT_L[5]` selects 32 or 64 samples,
//!    [6] is the current playing bank and [7] enables CH3 playback. The CPU
//!    window `$0400_0090..=$0400_009F` accesses bank [6] XOR 1 even when
//!    CH3 is inactive. Master disable clears [6] to zero and exposes bank 1.
//!    Fetch high nibble then low nibble, at `8 * (2048 - period)` GBA master
//!    ticks per sample. On a trigger with playback enabled, start at nibble
//!    0 of the selected bank in 32-sample mode, or bank 0 in 64-sample mode.
//!    In 32-sample mode wrap within that bank. In 64-sample mode toggle the
//!    playing-bank bit after every 32 nibbles, changing the CPU window
//!    immediately. A write to [6] replaces the bank selection; it does not
//!    restart the phase. The initial trigger on an inactive channel schedules
//!    its first fetch one period later. Bank window consensus \[5]\[6]\[10].
//!    Trigger bank and live timing use `NanoBoyAdvance` \[10]
//!    ([U-2653](../../../docs/unknowns/U-2653-gba-wave-live-bank.md)).
//!
//! 3. **Native signed stems.** Use four signed digital stems at the GBA
//!    mixer input before stereo routing, side volume and PSG ratio. An
//!    inactive generator or a disabled channel DAC contributes zero.
//!    The DAC enable here is a digital gate. This path has no per-channel
//!    analog conversion, VIN input or GB analog high-pass stage.
//!    - CH1 and CH2 use `+8 * envelope_volume` on a high duty step and
//!      `-8 * envelope_volume` on a low step. A pulse trigger resets its duty phase to 0. Native high steps at phase 0..7
//!      are {0}, {0,1}, {0,1,2,3}, {0,1,2,3,4,5} respectively for duty 0..3.
//!    - CH3 uses `(raw_nibble - 8) * 4 * gain`. For `SOUND3CNT_H[14:13]`
//!      equal to 0, 1, 2, 3, gain is 0, 4, 2, 1 respectively. Bit 15 forces
//!      gain 3, even if [14:13] would mute. Center the unscaled nibble before
//!      applying the gain, preserving fractional volume in the stem units.
//!    - CH4 uses `+8 * envelope_volume` when the shifted-out LFSR bit is 1,
//!      and the negative when it is 0.
//!
//!    Signed amplitude and duty phase use `NanoBoyAdvance` \[10]. The regular
//!    digital-output and mask accessors remain available per §1. The native
//!    signed path uses the raw duty/LFSR polarity and unscaled wave nibble;
//!    a post-volume, unsigned 4-bit wave result cannot recover the stem.
//!    A native CH1/2/4 DAC gate is open if `NRx2[7:3]` is nonzero. Clearing
//!    that field disables the channel, and opening it again requires a
//!    trigger to restart output. Native envelope timing around live writes
//!    remains open ([U-2654](../../../docs/unknowns/U-2654-gba-psg-live-envelope.md)).
//!
//! 4. **Division of responsibility.** Deliver the native per-channel
//!    contributions through the #462 stem interface, with the shared
//!    2,097,152 Hz advancement API and 512 Hz native frame sequencer. The
//!    GBA board applies `SOUNDCNT_L` stereo selection/volume and
//!    `SOUNDCNT_H[1:0]` (25%, 50%, 100%, prohibited), adds Direct Sound and
//!    applies `SOUNDBIAS` and PWM. See `crates/top-core/src/gba/sound.rs`
//!    for the integer arithmetic, master-off behavior and 48 kHz projection.
//!    For native `PsgStems`, carry the same unscaled contribution in both
//!    `channels[ch]` positions. The board applies `routing` and `volumes`
//!    exactly once per side.
//!    This follows the #462 project boundary.
//!
//! 5. **Independent native PSG vectors.** Put byte `0xA3` in bank 0 and
//!    `0xC5` in bank 1 at offset 0. With [6] set, the CPU reads `0xA3`.
//!    Trigger with [7:5] = `111` and period 2047 on an idle channel. First
//!    fetch is nibble A at tick +8, next is 3 at +16. With force-75% set,
//!    the respective signed stems are +24 and -60. Immediately after the
//!    trigger the CPU reads `0xC5`. After fetch 32 it reads `0xA3`; fetch
//!    33 yields nibble C, or +48 at forced 75%. Independently a pulse at
//!    duty 0, phase 0, envelope 15 yields +120 and the next step -120.
//!    With CH3 full gain, nibbles 0, 8 and 15 yield -128, 0 and +112.
//!
//! \[10] [NanoBoyAdvance 55b5cf0ae3d9](https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354).
//! Under `src/nba/src/`: `bus/io.cc:62–123,438–489`; under `hw/apu/channel/`
//! in that tree, `wave_channel.cc:16–38,40–97,100–143`,
//! `wave_channel.hh:23–43`, `quad_channel.cc:17–127`, `noise_channel.cc:21–54,85–150`.
//!
//! ## 3. AGB host profile (`gb-agb`) for M-GB: boot identity and observable differences
//!
//! Running a Game Boy or Game Boy Color cartridge on a GBA is modelled as a
//! console profile (`gb-agb`) of the **M-GB machine** (not by booting the ARM
//! GBA core), carrying its own boot identity and hardware profile:
//!
//! 1. **Boot ROM identity.** Official AGB GB-mode boot ROM (`AGB` / `AGB0`,
//!    2,048 bytes split across `$0000–$00FF` and `$0200–$08FF`; `AGB` patches
//!    the cartridge-logo TOCTTOU bypass while retaining the half-logo compare;
//!    `consensus` \[1]\[2], `Core/gb.c:1677–1680`, `src/Power_Up_Sequence.md:18–19,
//!    173–177`).
//! 2. **Post-boot CPU register fingerprint (`PC = $0100`).** Verified by Mooneye
//!    `misc/boot_regs-A.gb` (SHA-1 `a3d1c15dfa3d13e7df188c215397607949b70ce8`)
//!    and Pan Docs `src/Power_Up_Sequence.md:214–243` (`consensus` \[2]\[5]):
//!    - **CGB-capable cartridge:** `A = $11`, **`B = $01`** (the `inc b` GBA
//!      detection flag tested by GBA-enhanced GBC titles), `F = $00` (`Z=0, N=0,
//!      H=0, C=0`, differing from CGB's `F = $80`), `C = $00`, `DE = $FF56`,
//!      `HL = $000D`, `SP = $FFFE`.
//!    - **DMG-only cartridge (compatibility mode):** `A = $11`,
//!      `B = (CGB title checksum or $00) + 1`, `F` = flags from that `inc b`
//!      (`N=0, C=0`), `C = $00`, `DE = $0008`, `HL = $991A` if `B` is `$44` or
//!      `$59` else `$007C`, `SP = $FFFE`.
//! 3. **Observable non-boot hardware differences vs CGB.**
//!    - **Audio (`Variant::AgbGbHost`):** digital PSG mixing (no analog DACs or
//!      `VIN`), inverted CH3 output, CH1/CH2/CH4 digital DC bias, Wave RAM reads
//!      return `$FF` and writes ignored while CH3 is active, clean `PCM12`/`PCM34`,
//!      no DMG wave corruption, AGB-specific `NR43` glitch pattern, and steeper
//!      analog HPF presentation (§9–§10, Cross-plan contract §2).
//!    - **Memory / PPU / IR:** no DMG OAM corruption bug; OAM `$FEA0–$FEFF` reads
//!      `(addr & $F0) | (addr >> 4)` and ignores writes (matching CGB-E \[1]
//!      `Core/memory.c:509–512,1344–1346`); CGB infrared port `RP` (`$FF56`) is
//!      absent (`Core/timing.c:130`).
//! 4. **Presentation (160×144 centred vs stretched).** The canonical GB PPU
//!    output remains digital `160×144` pixels (ADR-0005 §3 \[9]). The physical
//!    GBA `240×160` display's centred (`160×144` boxed) and stretched (`240×144`
//!    wide) L/R-shoulder modes, plus GBA LCD colourimetry, are **host
//!    presentation** options in `top-enhance` / frontend and never alter the
//!    canonical video digest.
//!
//! ## 4. Parallel crate ownership and time-domain rule
//!
//! 1. **Time domains.** `DomainId::Gb` and `DomainId::Gba` remain **distinct**
//!    append-only tags in `crates/top-time` (both at `16,777,216 Hz = 2^24 Hz`)
//!    with an explicit 1:1 edge conversion helper when needed, so foreign-domain
//!    rejection, movie/netplay headers and savestate tags stay per system family.
//! 2. **Crate ownership.** **M-GB creates and owns `crates/top-gb-apu` first**
//!    (shipping `Dmg`, `Mgb`, `Cgb0..CgbE`, `AgbGbHost`, and the shared host
//!    clock/divider/reset/register/stem interface plus the `AgbNative` variant
//!    slot). **M-GBA extends `Variant::AgbNative` in place** inside
//!    `crates/top-gb-apu` (adding banked Wave RAM, 64-sample dual-bank playback,
//!    CH3 75% force-volume, GBA zero-mask readback, and NanoBoyAdvance-settled
//!    quirks) **without forking the crate** and without breaking M-GB callers.
//! 3. **Audio layer boundary.** Direct Sound FIFOs A/B, Sound DMA, `SOUNDCNT_H`
//!    PSG-plus-FIFO digital mixing, and `SOUNDBIAS` clamping/PWM quantization
//!    live in M-GBA's GBA audio layer, consuming `top-gb-apu` as a pure 4-channel
//!    PSG device.
//! 4. **Append-only savestate evolution.** `top-gb-apu`'s `Stateful` chunk stays
//!    append-only: extending `AgbNative` fields bumps the chunk version cleanly
//!    while preserving M-GB savestate compatibility.
//!
//! # Known unknowns
//!
//! - [U-2030] — DIV-APU frame sequencer across CGB speed switch and STOP.
//! - [U-2031] — CH1 sweep 1 MHz shift-add pipeline and mid-calculation `NR10` glitches.
//! - [U-2032] — Volume envelope "zombie mode" mutations across silicon revisions.
//! - [U-2033] — DMG/MGB Wave RAM retrigger corruption variants and unit dispersion.
//! - [U-2034] — CH4 noise LFSR DMG feedback latch, trigger alignment, and `NR43` glitches.
//! - [U-2035] — Per-channel DAC curves, discharge transients, and board analog filters.
//! - [U-2036] — CGB `PCM12`/`PCM34` read glitch masks, CGB-D/E phantom duty step, and delayed envelope.
//! - [U-2037] — DMG inactive-channel clocking and AGB CH3 length-expiry sample latch.
//! - [U-2038] — Native AGB PSG divergences (wave RAM banking, envelope re-enable, `SOUNDBIAS` quantization).
//!
//! # References
//!
//! 1. Lior Halphon (`LIJI32`), [SameBoy at ea667ad79aa2](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d)
//!    (M-GB reference authority): `Core/apu.h:1–261`, `Core/apu.c:127–2185`,
//!    `Core/timing.c:260–310,455–535`, `Core/memory.c:502–520,637–646,1330–1360,1583–1591`,
//!    `Core/gb.c:1582–1685`, `Core/model.h:1–39`, `Core/sm83_cpu.c:30–55,309–317`.
//! 2. `gbdev` contributors, [Pan Docs at 728441ad5455](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b):
//!    `src/Audio.md`, `src/Audio_Registers.md`, `src/Audio_details.md`,
//!    `src/Power_Up_Sequence.md`, `src/Timer_Obscure_Behaviour.md`.
//! 3. Joonas Javanainen (`Gekkio`), [Game Boy: Complete Technical Reference at 8a7a0128e6cf](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21):
//!    `chapter/console/clocks.typ:1–120`, `appendix/memory-map.typ:28–76,184`.
//! 4. Sindre Aamås and libretro contributors, [Gambatte at c29be25df4e6](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd):
//!    `libgambatte/src/sound.cpp:1–206`, `libgambatte/src/gambatte-memory.cpp:649–930`,
//!    `libgambatte/src/sound/channel1.cpp`, `channel3.cpp`, `channel3.h`,
//!    `channel4.cpp`, `duty_unit.cpp`, `envelope_unit.cpp`, `length_counter.cpp`.
//! 5. Jeffrey Pfau (`endrift`) and contributors, [mGBA at 568c431e0dbd](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195):
//!    `src/gb/audio.c:1–1157`, `include/mgba/internal/gb/audio.h:1–257`,
//!    `src/gb/io.c:555–610`, `src/gb/timer.c:30–90`, `src/gb/gb.c:680–780`,
//!    `src/gba/audio.c:1–564`, `include/mgba/internal/gba/audio.h:1–291`,
//!    `src/gba/io.c:300–395`.
//! 6. ares contributors, [ares at f14ca4059b78](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558):
//!    `ares/gb/apu/apu.cpp`, `io.cpp`, `sequencer.cpp`, `square1.cpp`, `wave.cpp`,
//!    `noise.cpp`; `ares/gba/apu/apu.cpp`, `io.cpp`, `sequencer.cpp`, `square1.cpp`,
//!    `wave.cpp`, `noise.cpp`.
//! 7. Shay Green (`Blargg`), `dmg_sound` and `cgb_sound` test ROMs; Lior Halphon,
//!    `SameSuite` `apu/` test ROMs; Joonas Javanainen, `mooneye-test-suite`;
//!    Christoph Spörk (`c-sp`), `age-test-roms` and
//!    [game-boy-test-roms v7.0](https://github.com/c-sp/gameboy-test-roms/releases/tag/v7.0)
//!    (commit `8e1f6d7f3a1d8683f11fdf23008d1b1b26e51b52`).
//! 8. Tower of Power, `corpus/testroms/gb.sha1` (pinned test-ROM SHA-1 manifest).
//! 9. Tower of Power, [ADR-0002][adr0002], [ADR-0005][adr0005], `crates/top-audio/src/lib.rs`,
//!    `crates/top-time/src/lib.rs`, `crates/top-sm83/src/lib.rs`, and `docs/process/CLEAN-ROOM.md`.
//!
//! Research provenance for R-APU (#759) and cross-plan decision #462: the
//! research author inspected the cited `SameBoy`, Pan Docs, gb-ctr, Gambatte,
//! mGBA and ares sources to establish hardware behaviour, divergences and the
//! M-GB × M-GBA contract. A separate clean-room agent implements `top-gb-apu`
//! from this header and tests without opening reference emulator code.
//!
//! [adr0002]: ../../../docs/adr/0002-timebase-and-scheduling.md
//! [adr0005]: ../../../docs/adr/0005-presentation-enhancement-integrity.md
//! [U-2030]: ../../../docs/unknowns/U-2030-gb-apu-div-speed-switch-and-stop.md
//! [U-2031]: ../../../docs/unknowns/U-2031-gb-apu-sweep-calc-pipeline-and-nr10-glitches.md
//! [U-2032]: ../../../docs/unknowns/U-2032-gb-apu-envelope-zombie-mode-revisions.md
//! [U-2033]: ../../../docs/unknowns/U-2033-gb-apu-dmg-wave-ram-corruption-variants.md
//! [U-2034]: ../../../docs/unknowns/U-2034-gb-apu-noise-lfsr-nr43-glitches-and-dmg-latch.md
//! [U-2035]: ../../../docs/unknowns/U-2035-gb-apu-dac-curves-hpf-and-analog-stage.md
//! [U-2036]: ../../../docs/unknowns/U-2036-gb-apu-cgb-pcm12-pcm34-glitch-and-revisions.md
//! [U-2037]: ../../../docs/unknowns/U-2037-gb-apu-dmg-inactive-channel-clocks.md
//! [U-2038]: ../../../docs/unknowns/U-2038-gb-apu-agb-native-psg-divergences.md
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod channels;
mod inspect;
mod native;
mod regs;

pub use inspect::{ApuInspection, ChannelInspection, EnvelopeInspection, SweepInspection};
pub use native::AgbApu;

use channels::{Envelope, Noise, Pulse, Sweep, Voice, Wave};
use top_state::{Pod, StateError, Stateful, pod_struct};

/// PSG silicon and host-mode selection. Native AGB behaviour (banked Wave RAM,
/// signed stems, native registers) is [`AgbApu`], which wraps the `AgbNative` core.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Variant {
    Dmg = 0,
    Mgb = 1,
    Cgb0 = 2,
    CgbA = 3,
    CgbB = 4,
    CgbC = 5,
    CgbD = 6,
    CgbE = 7,
    AgbGbHost = 8,
    AgbNative = 9,
}

impl Variant {
    /// Default color hardware profile.
    pub const CGB: Self = Self::CgbE;

    const fn monochrome(self) -> bool {
        matches!(self, Self::Dmg | Self::Mgb)
    }

    const fn agb(self) -> bool {
        matches!(self, Self::AgbGbHost | Self::AgbNative)
    }

    const fn early_envelope(self) -> bool {
        matches!(
            self,
            Self::Dmg | Self::Mgb | Self::Cgb0 | Self::CgbA | Self::CgbB | Self::CgbC
        )
    }

    const fn early_length(self) -> bool {
        matches!(self, Self::Cgb0 | Self::CgbA | Self::CgbB)
    }
}

/// Read-only context supplied by the bus owner at the register strobe.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BusContext {
    pub address_bus_low: u8,
    pub pc_low: u8,
    pub during_div_write: bool,
}

/// Levels held over an APU span. Stereo pairs are ordered left, right.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsgStems {
    pub digital: [u8; 4],
    pub dac_enabled: u8,
    pub active: u8,
    pub routing: u8,
    pub volumes: [u8; 2],
    pub channels: [[i16; 2]; 4],
    pub vin: [i16; 2],
}

/// Four-channel PSG running on host-supplied 2,097,152 Hz ticks and DIV edges.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent power, divider and host latches"
)]
pub struct Apu {
    variant: Variant,
    powered: bool,
    skip_edge: bool,
    divider_high: bool,
    double_speed: bool,
    stopped: bool,
    step: u8,
    phase: u8,
    regs: [u8; 22],
    wave_ram: [u8; 16],
    voices: [Voice; 4],
    envelopes: [Envelope; 3],
    pulses: [Pulse; 2],
    sweep: Sweep,
    wave: Wave,
    noise: Noise,
}

pod_struct!(Apu {
    1 => variant: Variant, 2 => powered: bool, 3 => skip_edge: bool, 4 => divider_high: bool,
    5 => double_speed: bool, 6 => stopped: bool, 7 => step: u8, 8 => phase: u8,
    9 => regs: [u8; 22], 10 => wave_ram: [u8; 16], 11 => voices: [Voice; 4],
    12 => envelopes: [Envelope; 3], 13 => pulses: [Pulse; 2], 14 => sweep: Sweep,
    15 => wave: Wave, 16 => noise: Noise,
});

const ENVELOPES: [(usize, usize); 3] = [(0, 2), (1, 7), (3, 17)];
const CONTROLS: [usize; 4] = [4, 9, 14, 19];

impl Apu {
    #[must_use]
    pub fn power_on(variant: Variant, initial_wave_ram: [u8; 16]) -> Self {
        Self {
            variant,
            powered: false,
            skip_edge: false,
            divider_high: false,
            double_speed: false,
            stopped: false,
            step: 0,
            phase: 0,
            regs: [0; 22],
            wave_ram: initial_wave_ram,
            voices: [Voice::ZERO; 4],
            envelopes: [Envelope::ZERO; 3],
            pulses: [Pulse::ZERO; 2],
            sweep: Sweep::ZERO,
            wave: Wave::ZERO,
            noise: Noise::ZERO,
        }
    }

    pub fn hard_reset(&mut self, initial_wave_ram: [u8; 16]) {
        *self = Self::power_on(self.variant, initial_wave_ram);
    }

    pub const fn set_div_apu_level(&mut self, high: bool) {
        self.divider_high = high;
    }

    pub const fn set_double_speed(&mut self, double_speed: bool) {
        self.double_speed = double_speed;
    }

    pub const fn set_stopped(&mut self, stopped: bool) {
        self.stopped = stopped;
    }

    #[must_use]
    pub const fn host_signals_match(&self, tap: bool, double_speed: bool, stopped: bool) -> bool {
        self.divider_high == tap && self.double_speed == double_speed && self.stopped == stopped
    }

    pub fn div_apu_rising_edge(&mut self) {
        self.divider_high = true;
        if self.powered && !self.skip_edge && self.step == 7 {
            for (env, (channel, reg)) in self.envelopes.iter_mut().zip(ENVELOPES) {
                if self.voices[channel].active {
                    env.rise(self.regs[reg]);
                }
            }
        }
    }

    pub fn div_apu_falling_edge(&mut self) {
        self.divider_high = false;
        if !self.powered || core::mem::take(&mut self.skip_edge) {
            return;
        }
        if self.step & 1 == 0 {
            for (voice, reg) in self.voices.iter_mut().zip(CONTROLS) {
                if self.regs[reg] & 0x40 != 0 {
                    voice.clock_length();
                }
            }
        }
        let frequency = if self.step & 3 == 2 {
            self.sweep.clock(self.regs[0], &mut self.voices[0])
        } else {
            None
        };
        if let Some(frequency) = frequency {
            let [low, high] = frequency.to_le_bytes();
            self.regs[3] = low;
            self.regs[4] = (self.regs[4] & 0x40) | high;
        }
        // The countdown occurs on step 6, so a trigger after step 6
        // misses that decrement even when it precedes the step-7 volume edge.
        for (env, (channel, reg)) in self.envelopes.iter_mut().zip(ENVELOPES) {
            if self.voices[channel].active {
                match self.step {
                    6 => env.count_down(),
                    7 => env.clock(self.regs[reg]),
                    _ => {}
                }
            }
        }
        self.step = (self.step + 1) & 7;
        self.stop_disabled_timers();
    }

    fn frequency(&self, channel: usize) -> u16 {
        let high = CONTROLS[channel];
        u16::from_le_bytes([self.regs[high - 1], self.regs[high] & 7])
    }

    fn stop_disabled_timers(&mut self) {
        if !self.variant.monochrome() {
            for (pulse, voice) in self.pulses.iter_mut().zip(self.voices) {
                if !voice.active {
                    pulse.remaining = 0;
                }
            }
        }
        if !self.voices[2].active {
            self.wave.remaining = 0;
            self.wave.fetch_window = false;
        }
        if !self.voices[3].active {
            self.noise.remaining = 0;
        }
        for (envelope, (channel, _)) in self.envelopes.iter_mut().zip(ENVELOPES) {
            if !self.voices[channel].active {
                envelope.clock_high = false;
            }
        }
    }

    #[must_use]
    pub fn next_transition_apu_ticks(&self) -> u64 {
        if !self.powered || self.stopped && self.variant.monochrome() {
            return u64::MAX;
        }
        [
            self.pulses[0].remaining,
            self.pulses[1].remaining,
            if self.wave.fetch_window {
                1
            } else {
                self.wave.remaining
            },
            self.noise.remaining,
        ]
        .into_iter()
        .filter(|&remaining| remaining != 0)
        .map(u64::from)
        .min()
        .unwrap_or(u64::MAX)
    }

    /// Advance while publishing the levels held before each internal transition.
    pub fn advance_apu_ticks(&mut self, mut ticks: u64, mut on_span: impl FnMut(u64, PsgStems)) {
        while ticks != 0 {
            let edge = self.next_transition_apu_ticks();
            let elapsed = ticks.min(edge);
            on_span(elapsed, self.current_stems([0; 2]));
            if self.powered && !(self.stopped && self.variant.monochrome()) {
                self.phase = (self.phase + elapsed.to_le_bytes()[0] % 4) % 4;
            }
            if edge != u64::MAX {
                self.elapse(u16::try_from(elapsed).unwrap_or(0));
            }
            ticks -= elapsed;
        }
    }

    fn elapse(&mut self, ticks: u16) {
        let periods = [self.frequency(0), self.frequency(1), self.frequency(2)]
            .map(|frequency| 2048 - frequency);
        self.pulses[0].elapse(ticks, 2 * periods[0], self.regs[1] >> 6);
        self.pulses[1].elapse(ticks, 2 * periods[1], self.regs[6] >> 6);
        self.wave.elapse(ticks, periods[2], &self.wave_ram);
        let _ = self
            .noise
            .elapse(ticks, self.regs[18], self.variant.monochrome());
    }

    #[must_use]
    pub fn active_mask(&self) -> u8 {
        let [a, b, c, d] = self.voices.map(|voice| u8::from(voice.active));
        a | (b << 1) | (c << 2) | (d << 3)
    }

    #[must_use]
    pub fn dac_enabled_mask(&self) -> u8 {
        let [a, b, c, d] = core::array::from_fn(|ch| u8::from(self.dac(ch)));
        a | (b << 1) | (c << 2) | (d << 3)
    }

    #[must_use]
    pub fn digital_outputs(&self) -> [u8; 4] {
        let mut levels = [
            self.envelopes[0].volume * u8::from(self.pulses[0].latch),
            self.envelopes[1].volume * u8::from(self.pulses[1].latch),
            self.wave.output((self.regs[12] >> 5) & 3),
            self.envelopes[2].volume * u8::from(self.noise.shift_register & 1 != 0),
        ];
        for (level, voice) in levels.iter_mut().zip(self.voices) {
            *level *= u8::from(voice.active);
        }
        levels
    }

    #[must_use]
    pub fn current_stems(&self, vin: [i16; 2]) -> PsgStems {
        let digital = self.digital_outputs();
        let dac_enabled = self.dac_enabled_mask();
        let routing = self.regs[21];
        let master = self.regs[20];
        let volumes = [((master >> 4) & 7) + 1, (master & 7) + 1];
        let channels = core::array::from_fn(|channel| {
            let value = digital[channel];
            let level = if self.variant.agb() {
                i16::from(if self.variant == Variant::AgbGbHost && channel == 2 {
                    value ^ 15
                } else {
                    value
                })
            } else if dac_enabled & (1 << channel) != 0 {
                15 - 2 * i16::from(value)
            } else {
                0
            };
            [channel + 4, channel].map(|bit| if routing & (1 << bit) == 0 { 0 } else { level })
        });
        let vin = if self.variant.agb() {
            [0; 2]
        } else {
            [
                vin[0] * i16::from(master & 0x80 != 0),
                vin[1] * i16::from(master & 8 != 0),
            ]
        };
        PsgStems {
            digital,
            dac_enabled,
            active: self.active_mask(),
            routing,
            volumes,
            channels,
            vin,
        }
    }
}

impl Stateful for Apu {
    type Scalars = Apu;
    type Config = Variant;
    const CHUNK: [u8; 4] = *b"GBAP";
    const VERSION: u16 = 1;

    fn config(&self) -> &Variant {
        &self.variant
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn blocks<F: FnMut(&top_state::MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut top_state::MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Self, variant: &Variant) -> Result<(), StateError> {
        if s.valid(*variant) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
