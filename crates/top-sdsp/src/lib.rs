// SPDX-License-Identifier: MPL-2.0
//! Sony S-DSP — 8-voice BRR digital signal processor (`CXD1222Q-1` / integrated `S-APU`).
//!
//! # Used in
//!
//! Super Nintendo Entertainment System / Super Famicom (NTSC-J, NTSC-U and PAL)
//! across all hardware revisions (`consensus` \[1]\[2]\[4]\[5]):
//!
//! - Early multi-chip motherboards (`SHVC-CPU-01`) house a discrete Sony S-DSP
//!   (`CXD1222Q-1`) paired with the discrete Sony S-SMP (`CXP1100Q-1`), 64 KiB
//!   PSRAM (ARAM), an external stereo DAC (`NEC µPD6376`), and a `24.576 MHz`
//!   nominal ceramic resonator inside the `SHVC-SOUND` module.
//! - Mid-revision boards (`SNS-CPU-GPM-01/02`, `SNS-CPU-RGB-01/02`) place the
//!   discrete `CXD1222Q-1` and `CXP1100Q-1` directly on the main motherboard.
//! - Late boards (`SNS-CPU-APU-01`, `SNS-CPU-1CHIP-01/02/03`, `SNS-101` /
//!   `SHVC-101`) integrate the S-DSP and S-SMP into a single monolithic `S-APU`
//!   chip with identical digital S-DSP register and sequencer behaviour.
//!
//! # Overview
//!
//! The S-DSP is an 8-voice wavetable and echo processor operating directly out
//! of the 64 KiB Audio RAM (ARAM) shared with [Sony S-SMP](../../top-spc700/src/lib.rs).
//! Each voice decodes 4-bit Bit Rate Reduction (BRR) ADPCM blocks with 4 IIR
//! prediction filters, interpolates through a hardware 4-tap Gaussian ROM table,
//! optionally substitutes a shared 15-bit LFSR noise generator or applies
//! previous-voice pitch modulation, shapes amplitude with a per-voice ADSR or
//! GAIN envelope, pans into signed 16-bit stereo Main and Echo buses, and mixes
//! an ARAM-backed stereo echo ring buffer filtered by an 8-tap FIR filter
//! (`consensus` \[1]\[2]\[5]\[6]).
//!
//! **Clocking and 32-step sequencer.** Driven directly by the `24.576 MHz`
//! nominal (`24.60672 MHz` recommended `32,040 Hz` board-row default; see
//! `top-spc700` §6 and [U-1550]) ceramic resonator, the S-DSP executes a fixed
//! **32-step pipeline (`T0..T31`)** per stereo output sample. Each step lasts
//! `24` resonator ticks (`2` S-SMP input clocks = `1` normal-speed S-SMP bus
//! cycle = `1.024 MHz` nominal / `1.02528 MHz` default), producing one stereo
//! signed 16-bit PCM pair every `768` resonator ticks (`32,000 Hz` nominal /
//! `32,040 Hz` default). The ARAM bus runs at `F_apu / 8` (`3` bus slots per
//! step: `2` slots for S-DSP fetches/stores and `1` slot for S-SMP), interleaving
//! S-DSP memory traffic with S-SMP accesses without wait-stating the CPU
//! (`consensus` \[1]\[2]\[5]\[6]). Per Epic #651 \[7], `top-sdsp` is implemented
//! as a true **32-step sequencer interleaved with `top-spc700`**, saving its
//! exact step index (`0..31`) and in-flight latches so savestates and ADR-0013
//! debugger cuts restore bit-identically mid-sample.
//!
//! **Evidence tags** follow `docs/process/CLEAN-ROOM.md` \[7]: `hw-measured`,
//! `official`, `consensus` (≥ 2 independent accurate sources agree),
//! `single-source (<name>)` (pinned Mesen2 `20ba206c` decides divergences), and
//! `unknown` (`U-1550..U-1569`).
//!
//! # Register / port map
//!
//! The S-DSP exposes a 128-byte register file (`$00–$7F`) accessed indirectly by
//! the S-SMP via `$00F2` (`DSPADDR`) and `$00F3` (`DSPDATA`). Addresses
//! `$80–$FF` read back as read-only mirrors of `$00–$7F`; writes with
//! `DSPADDR.7 = 1` are ignored (`consensus` \[1]\[2]\[5]\[6]). Unassigned holes
//! (`$xA`, `$xB`, `$1D`, `$xE`) are plain 8-bit RAM-backed registers that store
//! and read back whatever byte is written (`consensus` \[1]\[2]).
//!
//! ## 1. Per-voice registers (`$x0–$x9`, where `x = 0..7`)
//!
//! ```text
//! Addr   Name      Access  Bit fields (MSB .. LSB)
//! $x0    VxVOLL    R/W     7..0: Left channel volume (signed i8, -128..+127)
//! $x1    VxVOLR    R/W     7..0: Right channel volume (signed i8, -128..+127)
//! $x2    VxPITCHL  R/W     7..0: Pitch counter step low 8 bits
//! $x3    VxPITCHH  R/W     7..6: unused (stored in reg RAM, masked off)  5..0: Pitch bits [13:8]
//! $x4    VxSRCN    R/W     7..0: Sample directory entry index (0..255)
//! $x5    VxADSR1   R/W     7:ADSR enable (1=ADSR, 0=GAIN)  6..4:Decay rate(DR)  3..0:Attack rate(AR)
//! $x6    VxADSR2   R/W     7..5:Sustain level(SL)  4..0:Sustain rate(SR)
//! $x7    VxGAIN    R/W     7:mode (0=Direct, 1=Custom)
//!                            if 0: 6..0 = direct 7-bit level (env = GAIN << 4)
//!                            if 1: 6..5 = curve (00=LinDec, 01=ExpDec, 10=LinInc, 11=BentInc),
//!                                  4..0 = rate (0..31)
//! $x8    VxENVX    R/W*    7:0  6..0: Current envelope high 7 bits (env >> 4); updated at Vx:S9
//! $x9    VxOUTX    R/W*    7..0: Current voice post-envelope output high byte (signed i8); at Vx:S8
//! ```
//!
//! ## 2. Global control, echo, and FIR registers
//!
//! ```text
//! Addr   Name      Access  Bit fields (MSB .. LSB)
//! $0C    MVOLL     R/W     7..0: Main volume Left (signed i8)
//! $1C    MVOLR     R/W     7..0: Main volume Right (signed i8)
//! $2C    EVOLL     R/W     7..0: Echo volume Left (signed i8)
//! $3C    EVOLR     R/W     7..0: Echo volume Right (signed i8)
//! $4C    KON       R/W     7..0: Voice 7..0 key-on trigger mask (latched every 2 samples)
//! $5C    KOFF      R/W     7..0: Voice 7..0 key-off mask (sampled every 2 samples)
//! $6C    FLG       R/W     7:Soft reset (1=reset voices)  6:Mute (1=silence DAC)
//!                          5:ECEN (1=disable echo ARAM writes)  4..0:Noise clock rate (0..31)
//! $7C    ENDX      R/W*    7..0: Voice 7..0 BRR end-block reached; ANY write clears all bits to $00
//! $0D    EFB       R/W     7..0: Echo feedback volume (signed i8)
//! $2D    PMON      R/W     7..1: Voice 7..1 pitch modulation enable  0:ignored (voice 0 cannot mod)
//! $3D    NON       R/W     7..0: Voice 7..0 noise generator enable (replaces BRR/Gaussian sample)
//! $4D    EON       R/W     7..0: Voice 7..0 echo input enable
//! $5D    DIR       R/W     7..0: Sample directory page (ARAM base = DIR << 8)
//! $6D    ESA       R/W     7..0: Echo ring buffer start page (ARAM base = ESA << 8)
//! $7D    EDL       R/W     7..4: unused (stored in reg RAM, masked off)  3..0: Echo delay (0..15)
//! $xF    FIRx      R/W     7..0: Echo FIR tap x coefficient (x=0..7 at $0F..$7F, signed i8)
//! ```
//!
//! `*` Writes to `VxENVX`, `VxOUTX`, and `ENDX` interact with the S-DSP's
//! internal output-register staging latches (`S5/S6/S7` -> `S7/S8/S9`); see §1.3.
//!
//! **Power-on and reset state.** Cold power-on register RAM contents are
//! undefined on real hardware (deterministic zero-fill in TopEmu's reference
//! profile; see [U-1556]). On both power-on and reset, internal `FLG` behaviour
//! is forced to **`$E0`** (`reset = 1`, `mute = 1`, `ECEN = 1`, `noise rate = 0`)
//! even if the external `$6C` register RAM reads back another value (`consensus`
//! \[1]\[2]\[5], `Dsp.cpp:36–51`, `dsp.hpp:47–78`). Reset also initializes
//! `Step = 0`, `Counter = 0`, `EveryOtherSample = 1`, `NoiseLfsr = $4000`,
//! `EchoHistoryPos = 0`, and `EchoOffset = 0`.
//!
//! # Behaviour and quirks
//!
//! ## 1. Exact 32-step sequencer per output sample (`T0..T31`)
//!
//! Both Mesen2 (`Dsp.cpp:277–376` \[1]) and ares (`dsp.cpp:36–184` \[2]),
//! derived from blargg's and anomie's hardware measurements (`hw-measured` /
//! `consensus` \[1]\[2]\[5]), execute the exact same 32-step schedule per stereo
//! sample. Each row advances `Step = (Step + 1) & 31` (`1` normal S-SMP bus
//! cycle = `24` APU resonator ticks).
//!
//! ### 1.1 Master 32-step schedule (`T0..T31`)
//!
//! ```text
//! Step  Voice steps              Global / Echo work                     Registers read / written        ARAM accesses
//! T0    V0:S5, V1:S2             —                                      R: V0VOLR, V1ADSR1, V1PITCHL    R: V1 dir ptr (2 B)
//! T1    V0:S6, V1:S3             —                                      R: V1PITCHH, FLG.7, V1ADSR2/GN  R: V1 BRR hdr+b0 (2 B)
//! T2    V0:S7, V1:S4, V3:S1      —                                      R: V1VOLL, V3SRCN; W: ENDX      R: V1 BRR b1 (1 B if dec)
//! T3    V0:S8, V1:S5, V2:S2      —                                      R: V1VOLR, V2ADSR1, V2PITCHL;   R: V2 dir ptr (2 B)
//!                                                                       W: V0OUTX
//! T4    V0:S9, V1:S6, V2:S3      —                                      R: V2PITCHH, FLG.7, V2ADSR2/GN; R: V2 BRR hdr+b0 (2 B)
//!                                                                       W: V0ENVX
//! T5    V1:S7, V2:S4, V4:S1      —                                      R: V2VOLL, V4SRCN; W: ENDX      R: V2 BRR b1 (1 B if dec)
//! T6    V1:S8, V2:S5, V3:S2      —                                      R: V2VOLR, V3ADSR1, V3PITCHL;   R: V3 dir ptr (2 B)
//!                                                                       W: V1OUTX
//! T7    V1:S9, V2:S6, V3:S3      —                                      R: V3PITCHH, FLG.7, V3ADSR2/GN; R: V3 BRR hdr+b0 (2 B)
//!                                                                       W: V1ENVX
//! T8    V2:S7, V3:S4, V5:S1      —                                      R: V3VOLL, V5SRCN; W: ENDX      R: V3 BRR b1 (1 B if dec)
//! T9    V2:S8, V3:S5, V4:S2      —                                      R: V3VOLR, V4ADSR1, V4PITCHL;   R: V4 dir ptr (2 B)
//!                                                                       W: V2OUTX
//! T10   V2:S9, V3:S6, V4:S3      —                                      R: V4PITCHH, FLG.7, V4ADSR2/GN; R: V4 BRR hdr+b0 (2 B)
//!                                                                       W: V2ENVX
//! T11   V3:S7, V4:S4, V6:S1      —                                      R: V4VOLL, V6SRCN; W: ENDX      R: V4 BRR b1 (1 B if dec)
//! T12   V3:S8, V4:S5, V5:S2      —                                      R: V4VOLR, V5ADSR1, V5PITCHL;   R: V5 dir ptr (2 B)
//!                                                                       W: V3OUTX
//! T13   V3:S9, V4:S6, V5:S3      —                                      R: V5PITCHH, FLG.7, V5ADSR2/GN; R: V5 BRR hdr+b0 (2 B)
//!                                                                       W: V3ENVX
//! T14   V4:S7, V5:S4, V7:S1      —                                      R: V5VOLL, V7SRCN; W: ENDX      R: V5 BRR b1 (1 B if dec)
//! T15   V4:S8, V5:S5, V6:S2      —                                      R: V5VOLR, V6ADSR1, V6PITCHL;   R: V6 dir ptr (2 B)
//!                                                                       W: V4OUTX
//! T16   V4:S9, V5:S6, V6:S3      —                                      R: V6PITCHH, FLG.7, V6ADSR2/GN; R: V6 BRR hdr+b0 (2 B)
//!                                                                       W: V4ENVX
//! T17   V0:S1, V5:S7, V6:S4      —                                      R: V0SRCN, V6VOLL; W: ENDX      R: V6 BRR b1 (1 B if dec)
//! T18   V5:S8, V6:S5, V7:S2      —                                      R: V6VOLR, V7ADSR1, V7PITCHL;   R: V7 dir ptr (2 B)
//!                                                                       W: V5OUTX
//! T19   V5:S9, V6:S6, V7:S3      —                                      R: V7PITCHH, FLG.7, V7ADSR2/GN; R: V7 BRR hdr+b0 (2 B)
//!                                                                       W: V5ENVX
//! T20   V1:S1, V6:S7, V7:S4      —                                      R: V1SRCN, V7VOLL; W: ENDX      R: V7 BRR b1 (1 B if dec)
//! T21   V0:S2, V6:S8, V7:S5      —                                      R: V7VOLR, V0ADSR1, V0PITCHL;   R: V0 dir ptr (2 B)
//!                                                                       W: V6OUTX
//! T22   V0:S3a, V6:S9, V7:S6     Echo22: ptr, histPos++, FIR tap 0      R: V0PITCHH, FIR0; W: V6ENVX    R: Echo L (2 B)
//! T23   V7:S7                    Echo23: FIR taps 1, 2                  R: FIR1, FIR2; W: ENDX          R: Echo R (2 B)
//! T24   V7:S8                    Echo24: FIR taps 3, 4, 5               R: FIR3, FIR4, FIR5; W: V7OUTX  —
//! T25   V0:S3b, V7:S9            Echo25: FIR taps 6, 7 (wrap+clamp)     R: FIR6, FIR7; W: V7ENVX        R: V0 BRR hdr+b0 (2 B)
//! T26   —                        Echo26: Main L + Echo L, EFB L/R       R: MVOLL, EVOLL, EFB            —
//! T27   —                        Misc27: PMON; Echo27: Main R + Echo R, R: PMON, MVOLR, EVOLR, FLG.6    —
//!                                  FLG.6 mute, emit stereo pair to DAC
//! T28   —                        Misc28: DIR, NON, EON; Echo28: ECEN L  R: DIR, NON, EON, FLG.5         —
//! T29   —                        Misc29: toggle EOS, clr KON;           R: EDL (if off==0), ESA, FLG.5  W: Echo L (2 B if !ECEN)
//!                                  Echo29: EDL/offset, wr L, ESA, ECEN R
//! T30   V0:S3c                   Misc30: latch KON/KOFF, tick counter,  R: KOFF, FLG[4:0], FLG.7,       W: Echo R (2 B if !ECEN)
//!                                  noise LFSR; Echo30: wr R                V0ADSR2/V0GAIN
//! T31   V0:S4, V2:S1             —                                      R: V0VOLL, V2SRCN               R: V0 BRR b1 (1 B if dec)
//! ```
//!
//! ### 1.2 Voice pipeline stages (`S1..S9`)
//!
//! Voice 0 splits stage `S3` across three non-adjacent steps (`S3a` at `T22`,
//! `S3b` at `T25`, `S3c` at `T30`) to share the ARAM bus with the echo unit;
//! voices 1–7 execute `S3a`, `S3b`, and `S3c` together inside a single `S3`
//! step (`consensus` \[1]\[2]\[5], `DspVoice.cpp:193–384`, `voice.cpp:17–164`):
//!
//! 1. **`S1`:** Compute `SampleAddress = (latched_DIR << 8) + (latched_SRCN << 2)`
//!    from the `SourceNumber` latched by the preceding voice's `S1`, then load
//!    `SourceNumber = VxSRCN` for the current voice. Because `V(x+1):S1` runs
//!    immediately before `Vx:S2` around the 8-voice ring (`V0:S1` at `T17` ->
//!    `V1:S1` at `T20` computes V0's `SampleAddress` -> `V0:S2` at `T21`;
//!    `V1:S1` at `T20` -> `V2:S1` at `T31` computes V1's `SampleAddress` ->
//!    `V1:S2` at `T0`; and so on), each voice's `VxSRCN` is effectively sampled
//!    4 steps before its `S2` directory fetch (`12` steps earlier for `V1` across
//!    echo), and `DIR` latched at `T28` first takes effect on `V1`'s directory
//!    address computed at `T31` (`consensus` \[1]\[2]\[5]).
//! 2. **`S2`:** Read 16-bit little-endian `BrrNextAddress` from ARAM at
//!    `SampleAddress` (start pointer if `keyOnDelay != 0`) or `SampleAddress + 2`
//!    (loop pointer if `keyOnDelay == 0`), wrapping mod 64 KiB. Latch `VxADSR1`
//!    and low 8 bits of `VxPITCHL`.
//! 3. **`S3a`:** OR `(VxPITCHH & $3F) << 8` into latched 14-bit `Pitch`.
//! 4. **`S3b`:** Read `BrrHeader = ARAM[brrAddr]` and first data byte
//!    `BrrData = ARAM[(brrAddr + brrOffset) & $FFFF]`.
//! 5. **`S3c`:** Apply `PMON` pitch modulation (if `PMON.x` latched); handle
//!    `keyOnDelay` startup; compute 4-tap Gaussian interpolation (or substitute
//!    noise if `NON.x` latched); apply envelope gain (`VoiceOutput = ((sample *
//!    env) >> 11) & ~1`, `envOut = env >> 4`); check live `FLG.7` or
//!    `BrrHeader[1:0] == 0b01` (end without loop -> Release + `env = 0`); on
//!    active `everyOtherSample` ticks apply latched `KOFF` then `KON`; if
//!    `keyOnDelay == 0`, step ADSR/GAIN/Release envelope for the next sample.
//! 6. **`S4`:** Clear `Looped = 0`. If `interpPos >= $4000`, read second BRR byte
//!    `ARAM[(brrAddr + brrOffset + 1) & $FFFF]`, decode 4 BRR samples into the
//!    12-sample ring buffer, and advance `brrOffset += 2` (if `>= 9`, reset
//!    `brrOffset = 1` and advance `brrAddr` to `BrrNextAddress` setting
//!    `Looped = 1 << x` if `BrrHeader.0 == 1`, else `brrAddr + 9`). Update
//!    `interpPos = min((interpPos & $3FFF) + Pitch, $7FFF)`. Accumulate **Left**
//!    voice output (`VxVOLL`) into `OutSamples[L]` and (if `EON.x`) `EchoOut[L]`.
//! 7. **`S5`:** Accumulate **Right** voice output (`VxVOLR`) into `OutSamples[R]`
//!    and (if `EON.x`) `EchoOut[R]`. Stage `VoiceEndBuffer = ENDX | Looped`
//!    (clearing bit `x` if `keyOnDelay == 5`).
//! 8. **`S6`:** Stage `OutRegBuffer = (VoiceOutput >> 8) as u8`.
//! 9. **`S7`:** Commit `ENDX = VoiceEndBuffer` (now readable). Stage
//!    `EnvRegBuffer = envOut`.
//! 10. **`S8`:** Commit `VxOUTX = OutRegBuffer` (now readable).
//! 11. **`S9`:** Commit `VxENVX = EnvRegBuffer` (now readable).
//!
//! ### 1.3 `ENDX` / `OUTX` / `ENVX` staging latch write-override quirk
//!
//! Because `ENDX` (`S5 -> S7`), `VxOUTX` (`S6 -> S8`), and `VxENVX` (`S7 -> S9`)
//! pass through a 2-step staging buffer before committing to readable register
//! RAM, an S-SMP write to `VxENVX` (`$x8`) or `VxOUTX` (`$x9`) overwrites the
//! staging buffer `EnvRegBuffer` / `OutRegBuffer` (causing the written byte to
//! reappear at `S9` / `S8` instead of the computed value if written 1–2 steps
//! earlier), and **any** write to `ENDX` (`$7C`) immediately clears both `$7C`
//! and `VoiceEndBuffer` to `$00`, suppressing any `S5`-staged `ENDX` bit due to
//! commit at `S7` (`consensus` \[1]\[2]\[5], `Dsp.cpp:113–129`, `memory.cpp:36–39,88–93`).
//!
//! ### 1.4 ARAM interleaving with S-SMP and mid-sample restore
//!
//! Each `1.024 / 1.02528 MHz` step corresponds to `1` normal S-SMP bus cycle
//! interleaved with `1` S-DSP step (`T0..T31`). On the physical `3.072 MHz` ARAM
//! bus, the S-DSP owns 2 slots and the S-SMP owns 1 slot per step; in both
//! Mesen2 (`Spc.cpp:166,225,274`) and ares (`timing.cpp:19,23`, `dsp.cpp:187`),
//! an S-SMP bus cycle steps the S-DSP **before** executing the S-SMP memory read
//! or write of that cycle (sub-step 3-slot hardware phase ordering when SMP and
//! DSP target the same byte on the same step is recorded in [U-1558]).
//!
//! Savestates and ADR-0013 debugger cuts **never** wait for `Step == 0` or flush
//! a partial sample: the `top-sdsp` savestate chunk serializes `Step` (`0..31`),
//! `Counter`, `EveryOtherSample`, `NoiseLfsr`, all 128 external + internal
//! registers, all 8 voices' BRR/interpolation/envelope/keyonDelay state, all
//! in-flight shared pipeline latches (`SampleAddress`, `BrrNextAddress`,
//! `SourceNumber`, `BrrHeader`, `BrrData`, `Pitch`, `Adsr1`, `VoiceOutput`,
//! `Looped`, `EnvRegBuffer`, `OutRegBuffer`, `VoiceEndBuffer`), `OutSamples`,
//! and all echo ring/history/FIR/pointer latches. Restoring at any `Step` in
//! `0..31` resumes bit-identically with an uninterrupted run.
//!
//! ## 2. BRR decoding, IIR prediction filters, and 12-sample ring buffer
//!
//! 1. **Block format.** Each BRR block is `9` bytes in ARAM: `1` header byte
//!    followed by `8` data bytes (`16` signed 4-bit two's-complement nibbles,
//!    high nibble `[7:4]` played before low nibble `[3:0]`; `consensus`
//!    \[1]\[2]\[5]\[6]):
//!    - Header bits `[7:4]`: shift range `S` (`0..=15`).
//!    - Header bits `[3:2]`: prediction filter `F` (`0..=3`).
//!    - Header bit `1`: loop flag `L` (`1` = loop on end block, `0` = silence).
//!    - Header bit `0`: end flag `E` (`1` = last block of sample/loop).
//! 2. **Nibble scaling (including invalid shifts `13..=15`).** Sign-extend the
//!    4-bit nibble `d` to `[-8, +7]`:
//!    - If `S <= 12`: `rd = (d << S) >> 1` (arithmetic right shift).
//!    - If `S >= 13` (`13, 14, 15`): hardware saturates to **`-2048` (`-$800`)**
//!      when `d < 0` and **`0`** when `d >= 0` (`consensus` / `hw-measured`
//!      \[1]\[2]\[5], `DspVoice.cpp:39–43`, `brr.cpp:15–20`).
//! 3. **IIR prediction filters and clamp-then-wrap 15-bit clipping.** Let `p1`
//!    and `p2` be the previous two decoded 15-bit signed samples (`[-16384,
//!    +16383]`, recovered as `ring_buf[pos - 1] >> 1` and `ring_buf[pos - 2] >> 1`).
//!    Using arithmetic right shifts (`>>`) in `i32` (`consensus` / `hw-measured`
//!    \[1]\[2]\[5], `DspVoice.cpp:45–63`, `brr.cpp:24–56`):
//!
//!    ```text
//!    Filter  Nominal gain           Exact integer hardware equation
//!    0       Direct                 s = rd
//!    1       +15/16 p1              s = rd + p1 + ((-p1) >> 4)
//!    2       +61/32 p1 - 15/16 p2   s = rd + (p1 << 1) + ((-(3 * p1)) >> 5) - p2 + (p2 >> 4)
//!    3       +115/64 p1 - 13/16 p2  s = rd + (p1 << 1) + ((-(13 * p1)) >> 6) - p2 + ((3 * p2) >> 4)
//!    ```
//!
//!    The filtered result is **first clamped to signed 16-bit `[-32768, 32767]`**,
//!    and **then wrapped to signed 15-bit** by shifting left 1 in 16-bit two's
//!    complement (`stored = (clamp16(s) as i16).wrapping_shl(1)`). Thus values in
//!    `[+16384, +32767]` wrap negative and `[-32768, -16385]` wrap positive in
//!    the stored 15-bit sample used by both subsequent filter taps and Gaussian
//!    interpolation (`consensus` / `hw-measured` \[1]\[2]\[5]).
//! 4. **12-sample ring buffer.** Each BRR decode consumes `2` data bytes (`4`
//!    nibbles) and writes `4` consecutive `i16` entries (`bufferPos` cycles
//!    `0 -> 4 -> 8 -> 0`), holding the 3 most recently decoded 4-sample groups
//!    needed for 4-tap interpolation across arbitrary pitch rates up to `4.0x`
//!    (`$3FFF`).
//!
//! ## 3. Gaussian interpolation and 512-entry hardware ROM table
//!
//! 1. **Index and tap selection.** From the 16-bit voice `interpPos`
//!    (`0..=$7FFF`), let `base = (bufferPos + (interpPos >> 12)) % 12` and
//!    fractional phase `d = (interpPos >> 4) & $FF` (`0..=255`). Fetch four
//!    consecutive ring-buffer entries `s0..s3` at `(base + 0..3) % 12` (wrapping
//!    mod 12) and four 12-bit positive coefficients from the silicon `GAUSS[512]`
//!    ROM table (`consensus` / `hw-measured` \[1]\[2]\[5]):
//!    - `t0 = (GAUSS[255 - d] * s0) >> 11`
//!    - `t1 = (GAUSS[511 - d] * s1) >> 11`
//!    - `t2 = (GAUSS[256 + d] * s2) >> 11`
//!    - `t3 = (GAUSS[d]       * s3) >> 11`
//! 2. **Wrap-then-clamp hardware overflow rule.** Hardware sums the first three
//!    taps with **16-bit signed wraparound**, then adds the fourth tap with
//!    **16-bit signed clamping**, and clears bit 0 (`consensus` / `hw-measured`
//!    \[1]\[2]\[5], `DspInterpolation.h:53–58`, `gaussian.cpp:31–37`):
//!
//!    ```text
//!    sum3 = (t0 + t1 + t2) as i16 as i32
//!    out  = clamp16(sum3 + t3) & !1
//!    ```
//!
//! 3. **Silicon-measured `GAUSS[512]` ROM table (`hw-measured` \[5], verified
//!    bit-identical across all 512 entries in Mesen2 \[1] and ares \[2]):**
//!
//!    ```text
//!      0:    0,    0,    0,    0,    0,    0,    0,    0,    0,    0,    0,    0,    0,    0,    0,    0,
//!     16:    1,    1,    1,    1,    1,    1,    1,    1,    1,    1,    1,    2,    2,    2,    2,    2,
//!     32:    2,    2,    3,    3,    3,    3,    3,    4,    4,    4,    4,    4,    5,    5,    5,    5,
//!     48:    6,    6,    6,    6,    7,    7,    7,    8,    8,    8,    9,    9,    9,   10,   10,   10,
//!     64:   11,   11,   11,   12,   12,   13,   13,   14,   14,   15,   15,   15,   16,   16,   17,   17,
//!     80:   18,   19,   19,   20,   20,   21,   21,   22,   23,   23,   24,   24,   25,   26,   27,   27,
//!     96:   28,   29,   29,   30,   31,   32,   32,   33,   34,   35,   36,   36,   37,   38,   39,   40,
//!    112:   41,   42,   43,   44,   45,   46,   47,   48,   49,   50,   51,   52,   53,   54,   55,   56,
//!    128:   58,   59,   60,   61,   62,   64,   65,   66,   67,   69,   70,   71,   73,   74,   76,   77,
//!    144:   78,   80,   81,   83,   84,   86,   87,   89,   90,   92,   94,   95,   97,   99,  100,  102,
//!    160:  104,  106,  107,  109,  111,  113,  115,  117,  118,  120,  122,  124,  126,  128,  130,  132,
//!    176:  134,  137,  139,  141,  143,  145,  147,  150,  152,  154,  156,  159,  161,  163,  166,  168,
//!    192:  171,  173,  175,  178,  180,  183,  186,  188,  191,  193,  196,  199,  201,  204,  207,  210,
//!    208:  212,  215,  218,  221,  224,  227,  230,  233,  236,  239,  242,  245,  248,  251,  254,  257,
//!    224:  260,  263,  267,  270,  273,  276,  280,  283,  286,  290,  293,  297,  300,  304,  307,  311,
//!    240:  314,  318,  321,  325,  328,  332,  336,  339,  343,  347,  351,  354,  358,  362,  366,  370,
//!    256:  374,  378,  381,  385,  389,  393,  397,  401,  405,  410,  414,  418,  422,  426,  430,  434,
//!    272:  439,  443,  447,  451,  456,  460,  464,  469,  473,  477,  482,  486,  491,  495,  499,  504,
//!    288:  508,  513,  517,  522,  527,  531,  536,  540,  545,  550,  554,  559,  563,  568,  573,  577,
//!    304:  582,  587,  592,  596,  601,  606,  611,  615,  620,  625,  630,  635,  640,  644,  649,  654,
//!    320:  659,  664,  669,  674,  678,  683,  688,  693,  698,  703,  708,  713,  718,  723,  728,  732,
//!    336:  737,  742,  747,  752,  757,  762,  767,  772,  777,  782,  787,  792,  797,  802,  806,  811,
//!    352:  816,  821,  826,  831,  836,  841,  846,  851,  855,  860,  865,  870,  875,  880,  884,  889,
//!    368:  894,  899,  904,  908,  913,  918,  923,  927,  932,  937,  941,  946,  951,  955,  960,  965,
//!    384:  969,  974,  978,  983,  988,  992,  997, 1001, 1005, 1010, 1014, 1019, 1023, 1027, 1032, 1036,
//!    400: 1040, 1045, 1049, 1053, 1057, 1061, 1066, 1070, 1074, 1078, 1082, 1086, 1090, 1094, 1098, 1102,
//!    416: 1106, 1109, 1113, 1117, 1121, 1125, 1128, 1132, 1136, 1139, 1143, 1146, 1150, 1153, 1157, 1160,
//!    432: 1164, 1167, 1170, 1174, 1177, 1180, 1183, 1186, 1190, 1193, 1196, 1199, 1202, 1205, 1207, 1210,
//!    448: 1213, 1216, 1219, 1221, 1224, 1227, 1229, 1232, 1234, 1237, 1239, 1241, 1244, 1246, 1248, 1251,
//!    464: 1253, 1255, 1257, 1259, 1261, 1263, 1265, 1267, 1269, 1270, 1272, 1274, 1275, 1277, 1279, 1280,
//!    480: 1282, 1283, 1284, 1286, 1287, 1288, 1290, 1291, 1292, 1293, 1294, 1295, 1296, 1297, 1297, 1298,
//!    496: 1299, 1300, 1300, 1301, 1302, 1302, 1303, 1303, 1303, 1304, 1304, 1304, 1304, 1304, 1305, 1305
//!    ```
//!
//!    *(Non-Gaussian interpolation modes offered as optional filters in Mesen2
//!    are host presentation only and never enter the canonical `top-sdsp` core.)*
//!
//! ## 4. Global rate counter and ADSR / GAIN / Release envelopes
//!
//! 1. **Global 15-bit rate counter.** Updated once per sample at `T30`: if
//!    `Counter == 0`, reload `Counter = $77FF` (`30,719`); else `Counter -= 1`
//!    (exact period `30,720 = 2048 * 3 * 5` samples, divisible by every rate
//!    `1..=31`). Rate `0` never fires. Rate `r` (`1..=31`) fires iff
//!    `(Counter + OFFSET[r]) % RATE[r] == 0` (`consensus` / `hw-measured`
//!    \[1]\[2]\[5], `Dsp.cpp:54–100`, `counter.cpp:4–47`):
//!
//!    ```text
//!    r     RATE   OFF   | r     RATE   OFF   | r     RATE   OFF   | r     RATE   OFF
//!    0     never  —     | 8     384    1040  | 16    64     0     | 24    10     536
//!    1     2048   0     | 9     320    536   | 17    48     1040  | 25    8      0
//!    2     1536   1040  | 10    256    0     | 18    40     536   | 26    6      1040
//!    3     1280   536   | 11    192    1040  | 19    32     0     | 27    5      536
//!    4     1024   0     | 12    160    536   | 20    24     1040  | 28    4      0
//!    5     768    1040  | 13    128    0     | 21    20     536   | 29    3      1040
//!    6     640    536   | 14    96     1040  | 22    16     0     | 30    2      0
//!    7     512    0     | 15    80     536   | 23    12     1040  | 31    1      0
//!    ```
//!
//! 2. **Envelope state machine (`env` in `0..=$7FF`, 11-bit unsigned).**
//!    Evaluated in `Vx:S3c` when `keyOnDelay == 0` (`consensus` / `hw-measured`
//!    \[1]\[2]\[5], `DspVoice.cpp:74–174`, `envelope.cpp:1–59`):
//!    - **Release mode** (overrides both ADSR and GAIN): `env = max(env - 8, 0)`
//!      every sample (`rate = 31` unconditionally).
//!    - **ADSR mode (`latched_ADSR1.7 == 1`, reads `VxADSR2`):**
//!      - *Attack:* if `AR == 15` (`$F`), `rate = 31`, `next = env + 1024`;
//!        otherwise `rate = AR * 2 + 1`, `next = env + 32`.
//!      - *Decay:* `rate = DR * 2 + 16`, `next = env - (((env - 1) >> 8) + 1)`.
//!      - *Sustain:* `rate = SR` (`ADSR2[4:0]`),
//!        `next = env - (((env - 1) >> 8) + 1)`.
//!    - **GAIN mode (`latched_ADSR1.7 == 0`, reads `VxGAIN`):**
//!      - *Direct (`GAIN.7 == 0`):* `rate = 31`, `next = (GAIN & $7F) << 4`.
//!      - *Custom (`GAIN.7 == 1`, `rate = GAIN[4:0]`):*
//!        - `00` Linear Decrease: `next = env - 32`
//!        - `01` Exponential Decrease: `next = env - (((env - 1) >> 8) + 1)`
//!        - `10` Linear Increase: `next = env + 32`
//!        - `11` Bent Increase: `next = env + (if prev_unclamped_env < $600 { 32 } else { 8 })`
//!          *(Quirk: the `$600` threshold tests the **previous sample's
//!          pre-clamped** calculated `next` value, cast unsigned 16-bit/32-bit,
//!          NOT the current clamped `env`!)*
//!    - **Decay -> Sustain transition:** If `mode == Decay` and
//!      `(next >> 8) == (sustain_source >> 5)`, switch to `Sustain` (where
//!      `sustain_source` is `VxADSR2` if `ADSR1.7 == 1` and **`VxGAIN`** if
//!      `ADSR1.7 == 0` — hardware checks Decay-to-Sustain even when in GAIN mode!).
//!    - **Pre-clamp save and Attack -> Decay transition:** Save `prev_unclamped_env
//!      = next`. If `next < 0 || next > $7FF`, clamp `next` to `0` or `$7FF`,
//!      and if `mode == Attack`, switch to `Decay` (**both** overflow `> $7FF`
//!      and underflow `< 0` when switching from Attack into a decreasing GAIN
//!      mode trigger the Attack -> Decay transition!).
//!    - **Counter commit:** Update `env = next` only if `CheckCounter(rate)` is
//!      true for the current `T30` counter value.
//! 3. **Applying envelope to voice output.** In `Vx:S3c` (before updating `env`):
//!    `VoiceOutput = ((sample * env) >> 11) & !1`, `envOut = (env >> 4) as u8`.
//!
//! ## 5. Noise generator (`NON`, `FLG[4:0]`)
//!
//! A single 15-bit LFSR (`NoiseLfsr`, reset to `$4000`) is shared by all voices.
//! At `T30`, after decrementing `Counter`, if `CheckCounter(FLG & $1F)` is true:
//!
//! ```text
//! feedback  = ((NoiseLfsr << 14) ^ (NoiseLfsr << 13)) & $4000
//! NoiseLfsr = (NoiseLfsr >> 1) | feedback
//! ```
//!
//! In `Vx:S3c`, if latched `NON.x == 1`, the interpolated BRR sample is replaced
//! by `(NoiseLfsr << 1) as i16` **before** envelope multiplication, volume
//! panning, echo routing, and pitch modulation of voice `x + 1` (`consensus`
//! \[1]\[2]\[5], `Dsp.cpp:365–370`, `DspVoice.cpp:277–281`, `misc.cpp:24–28`).
//!
//! ## 6. Pitch modulation (`PMON`)
//!
//! `PMON` (`$2D`) is latched at `T27` with bit 0 forced to `0` (voice 0 cannot
//! be pitch-modulated). In `Vx:S3c`, when `latched_PMON.x == 1` (`x = 1..7`),
//! voice `x`'s latched 14-bit `Pitch` is modulated by the **previous voice's**
//! (`x - 1`) post-envelope `VoiceOutput` (before `VxVOL`, signed 16-bit with
//! bit 0 = 0; `consensus` / `hw-measured` \[1]\[2]\[5], `DspVoice.cpp:247–252`,
//! `voice.cpp:51–53`):
//!
//! ```text
//! Pitch = Pitch + (((prev_voice_output >> 5) * Pitch) >> 10)
//! ```
//!
//! Because `prev_voice_output >> 5` lies in `[-1024, +1023]`, modulated `Pitch`
//! always stays in `[0, $7FFD]` (non-negative, 15-bit). `interpPos` is still
//! clamped to `$7FFF` in `S4`.
//!
//! ## 7. `KON` / `KOFF` / `ENDX` timing and 5-sample key-on delay
//!
//! 1. **2-sample polling cadence (`everyOtherSample`).** `KON` and `KOFF` are
//!    only polled every **other** stereo sample (`64` S-DSP steps, `~16 kHz`;
//!    `consensus` / `hw-measured` \[1]\[2]\[5], `Dsp.cpp:344–360`,
//!    `misc.cpp:10–21`):
//!    - Writing `KON` (`$4C`) updates both register `$4C` and internal
//!      `NewKeyOn`. (Reading `$4C` always returns the last byte written, never
//!      auto-cleared!)
//!    - At `T29`, `everyOtherSample` toggles (`0 <-> 1`). When it becomes `1`,
//!      internal `NewKeyOn &= !KeyOn` clears bits that were keyed on 2 samples
//!      earlier.
//!    - At `T30`, when `everyOtherSample == 1`, `KeyOn = NewKeyOn` and
//!      `KeyOff = KOFF`.
//!    - Because `KON` is latched every 2 samples and cleared on the next active
//!      `T29`, software must wait at least 2 samples (~62.5 µs) before writing a
//!      new `KON` pulse if it wants to guarantee the previous `KON` was seen.
//! 2. **Voice `S3c` handling and `KOFF` vs `KON` precedence.** On active
//!    `everyOtherSample` ticks in `Vx:S3c`:
//!    - If `KeyOff.x == 1`, switch `envMode = Release`.
//!    - If `KeyOn.x == 1`, set `keyOnDelay = 5` and `envMode = Attack`.
//!    - Thus on the same sample, `KON` overrides `KOFF`; however, if software
//!      leaves `KOFF.x = 1` across the following 2-sample cycle, `KOFF` will
//!      immediately force the voice back into `Release`!
//! 3. **5-sample key-on startup sequence (`keyOnDelay = 5 -> 0`).** While
//!    `keyOnDelay > 0` in `Vx:S3c`:
//!    - When `keyOnDelay == 5`: load `brrAddr = BrrNextAddress` (start pointer
//!      fetched in `S2`), reset `brrOffset = 1`, `bufferPos = 0`, and force
//!      `BrrHeader = 0` (ignoring any `E` bit on that startup sample; `ENDX.x`
//!      is cleared at `S5` and visible at `S7`).
//!    - Force `env = 0`, `prev_unclamped_env = 0`, and `Pitch = 0` (voice is
//!      silent during all 5 key-on startup samples, and `envelopeRun` is skipped
//!      while `keyOnDelay > 0`).
//!    - Decrement `keyOnDelay -= 1`; set `interpPos = if (keyOnDelay & 3) != 0
//!      { $4000 } else { 0 }`. This forces `3` BRR 4-sample decodes across the
//!      startup window (`keyOnDelay` transitions `4 -> 3 -> 2 -> 1`, filling all
//!      12 ring-buffer slots) before normal playback begins on the 6th sample!
//! 4. **`FLG.7` soft reset and BRR end-without-loop.** Checked **live** (not
//!    latched) in `Vx:S3c`: if `FLG.7 == 1` OR `(BrrHeader & $03) == $01`
//!    (`E = 1, L = 0`), immediately set `envMode = Release` and `env = 0`.
//!
//! ## 8. Echo unit, 8-tap FIR filter, `ESA` / `EDL` buffer, and ARAM code overlap
//!
//! 1. **Buffer addressing and `EDL = 0` quirk.** At `T22`, `echoPtr =
//!    ((latched_ESA << 8) + echoOffset) & $FFFF`. At `T29`:
//!    - **Only when `echoOffset == 0`**, reload `echoLength = (EDL & $0F) << 11`
//!      (`0` bytes for `EDL = 0`, `2,048..30,720` bytes = `512..7,680` stereo
//!      samples = `16..240 ms` at 32 kHz for `EDL = 1..15`). Changes to `EDL`
//!      mid-buffer therefore do not take effect until the ring wraps back to `0`!
//!    - Increment `echoOffset += 4`; if `echoOffset >= echoLength`, wrap
//!      `echoOffset = 0`.
//!    - **Critical `EDL = 0` quirk:** When `EDL == 0`, `echoLength == 0`, so
//!      `echoOffset` stays `0` every sample and the echo unit continuously reads
//!      and (when `ECEN == 0`) **overwrites the 4 bytes at `ESA*$100 .. +3`**!
//!      `EDL = 0` does **not** disable echo writes; only `FLG.5` (`ECEN = 1`)
//!      disables ARAM echo stores (`consensus` / `hw-measured` \[1]\[2]\[5]).
//! 2. **Split `FLG.5` (`ECEN`) latch and ARAM overlap with code.** `FLG.5` is
//!    latched at `T28` for the **Left** echo write (`T29`: writes `echoOut[L]`
//!    to `echoPtr..+1`) and re-latched at `T29` for the **Right** echo write
//!    (`T30`: writes `echoOut[R]` to `echoPtr+2..+3`). Toggling `FLG.5` between
//!    `T28` and `T29` therefore enables writing only one channel half! Because
//!    the echo ring lives in the same 64 KiB ARAM as S-SMP code, stack, sample
//!    directory, and BRR blocks, enabling `ECEN = 0` with an `ESA`/`EDL` range
//!    overlapping code or data actively corrupts (or intentionally mutates)
//!    those bytes every sample (`consensus` \[1]\[2]\[5]).
//! 3. **8-tap FIR filter (wrap taps `0..6`, clamp tap `7`).** At `T22` (`L`) and
//!    `T23` (`R`), the 16-bit signed ARAM sample is shifted right 1 (`s >> 1`,
//!    15-bit signed) into the 8-entry stereo history ring at `historyPos`
//!    (incremented mod 8 at `T22`). Each tap `k = 0..7` multiplies
//!    `history[(historyPos + k + 1) & 7]` (oldest at `k = 0`, newest at `k = 7`)
//!    by signed `FIR[k]` (`$0F + k*$10`) shifted `>> 6`. Taps are scheduled
//!    across `T22` (`0`), `T23` (`1,2`), `T24` (`3,4,5`), and `T25` (`6,7`).
//!    At `T25` (`consensus` / `hw-measured` \[1]\[2]\[5], `Dsp.cpp:131–194`,
//!    `echo.cpp:1–77`):
//!
//!    ```text
//!    sum7   = (tap0 + tap1 + tap2 + tap3 + tap4 + tap5 + tap6) as i16 as i32
//!    echoIn = clamp16(sum7 + (tap7 as i16 as i32)) & !1
//!    ```
//!
//! 4. **Echo feedback (`EFB`).** At `T26`, for both Left and Right:
//!    `echoOut = clamp16(echoOut + (((echoIn * EFB) >> 7) as i16 as i32)) & !1`.
//!    `echoOut[L]` and `echoOut[R]` are zeroed immediately after their `T29`/`T30`
//!    store slots (even if `ECEN == 1` suppressed the ARAM write).
//!
//! ## 9. Main and echo volumes, stereo accumulation, output clamp, and `FLG.6` mute
//!
//! 1. **Per-voice accumulation and clamping.** In `Vx:S4` (Left) and `Vx:S5`
//!    (Right), compute `amp = (VoiceOutput * VxVOL) >> 7`, add to
//!    `OutSamples[ch]` and **clamp to `[-32768, 32767]` after each voice**. If
//!    latched `EON.x == 1`, also add `amp` to `EchoOut[ch]` and **clamp to
//!    `[-32768, 32767]` after each voice** (`consensus` \[1]\[2]\[5]).
//! 2. **Final Main + Echo stereo output clamp.** At `T26` (Left) and `T27`
//!    (Right):
//!
//!    ```text
//!    final[ch] = clamp16(((OutSamples[ch] * MVOL[ch]) >> 7) + ((EchoIn[ch] * EVOL[ch]) >> 7))
//!    ```
//!
//!    `OutSamples[L/R]` are cleared to `0` at `T27` after emitting the stereo
//!    pair to the DAC.
//! 3. **`FLG.6` global mute.** Checked at `T27`: when `FLG.6 == 1`, both Mesen2
//!    (`Dsp.cpp:324–332`) and ares (`echo.cpp:95–102`) output `(0, 0)` digitally.
//!    Real hardware's mute gate produces a brief ~37-sample analog DAC transient
//!    on transition (tracked in [U-1557]).
//!
//! ## 10. Clock rate and canonical 48 kHz integer output path (ADR-0005 & Epic #651 D3)
//!
//! Per `top-spc700` §6 and Epic #651 decisions D3 and D4 \[7], the APU runs in
//! its own integer time domain clocked by the board-row ceramic resonator
//! frequency `F_apu` (recommended default **`24,606,720 Hz`** -> **`32,040 Hz`**
//! S-DSP stereo sample rate; alternate nominal board row **`24,576,000 Hz`** ->
//! **`32,000 Hz`**). `top-sdsp` itself is strictly `#![no_std]` with zero
//! floating-point arithmetic and emits raw native signed 16-bit stereo pairs
//! `(left: i16, right: i16)` at `F_dsp = F_apu / 768` (one pair every `32`
//! steps, at `T27`).
//!
//! **Exact integer rational conversion to TopEmu's canonical 48,000 Hz grid
//! (ADR-0005 §4 \[7]):**
//!
//! ```text
//! Board-row clock          F_apu (Hz)   F_dsp (Hz)  Native / 48 kHz   APU ticks / 48 kHz  DSP steps / 48 kHz
//! Default (32,040 Hz)      24,606,720   32,040      267 / 400         12,816 / 25         534 / 25
//! Nominal (32,000 Hz)      24,576,000   32,000      2 / 3             512 (exact)         64 / 3
//! Warm mean (32,076 Hz)    24,634,368   32,076      2,673 / 4,000     128,304 / 250       5,346 / 250
//! General integer F_dsp    F_dsp * 768  F_dsp       F_dsp / 48,000    (F_dsp*768)/48,000  (F_dsp*32)/48,000
//! ```
//!
//! 1. **Retained exact rational phase.** In `top-audio`'s SNES mixer device,
//!    output frame `n` on the canonical `48,000 Hz` grid sits at exact rational
//!    native sample position `s(n) = n * num / den` where `num = F_dsp / g`,
//!    `den = 48_000 / g`, `g = gcd(F_dsp, 48_000)`. Rather than multiplying `n`
//!    in float or dropping fractional remainders at frame boundaries, the mixer
//!    maintains an exact integer phase state `(native_sample_index: u64,
//!    phase_num: u32)` with `0 <= phase_num < den`, advancing by `phase_num +=
//!    num` (carrying `phase_num / den` native samples and retaining
//!    `phase_num % den`) on every `48,000 Hz` frame.
//! 2. **Deterministic integer interpolation and single saturation.** All
//!    resampling arithmetic in `top-audio` uses fixed-point integers (`i64`
//!    accumulators, zero floats) and saturates **once** to `[i16; 2]` on final
//!    `PcmBatch` output (ADR-0005 §4). The exact canonical integer kernel choice
//!    (area/box integration vs Q15 polyphase windowed-sinc over the `32,040 ->
//!    48,000 Hz` upsampling ratio) is tracked in [U-1559] for ADR #869.
//! 3. **Savestate and cut continuity.** The retained rational phase, native
//!    history ring buffer, and `top-sdsp`'s `Step 0..31` state are all machine
//!    state serialized in savestates and retained across ADR-0013 cuts, ensuring
//!    bit-identical 48 kHz PCM digests across splits, rewinds, and mid-sample
//!    restores.
//! 4. **Machine state vs host presentation.** `top-sdsp` always computes
//!    hardware-authentic 4-tap Gaussian interpolation and digital `FLG.6` mute.
//!    Optional non-Gaussian interpolators (cubic/sinc), per-voice debug mutes,
//!    and analog board RC low-pass filters (`SHVC-SOUND` vs `1CHIP` analog EQ,
//!    [U-1557]) belong exclusively to host presentation (`top-enhance`), never
//!    the canonical audio digest.
//!
//! ## 11. Reference emulator divergence summary
//!
//! Mesen2 (`20ba206c`) and ares (`f14ca405`) share blargg/anomie's hardware-
//! measured 32-step S-DSP model and agree across nearly every digital equation
//! (`consensus` \[1]\[2]\[5]):
//!
//! ```text
//! Area                     Mesen2 (20ba206c)              ares (f14ca405)                  bsnes v115 / MAME / snes9x
//! 32-step schedule T0..T31 Exact 32-step hardware table   Identical 32-step table          bsnes: identical; MAME: sample-lvl
//! BRR filters + 15b wrap   Clamp16 then (s<<1) as i16     Identical                        bsnes: identical
//! Gaussian table (512x12b) Hardware ROM literal table     Analytical formula (0 diffs!)    bsnes: hardware ROM table
//! Gaussian overflow rule   Wrap taps 0..2, clamp + tap 3  Identical                        bsnes: identical
//! Rate counter (30,720)    Exact 32-entry rates & offsets Identical                        bsnes: identical
//! ADSR/GAIN + Bent _env    Exact incl. <0 Attack->Decay   Identical                        bsnes: identical
//! FIR overflow rule        Wrap taps 0..6, clamp + tap 7  Identical                        bsnes: identical
//! FLG.6 mute               Instant digital zero           Instant digital zero (notes hw)  Real hw: ~37-sample analog pulse
//! DSP steps on TEST wait   1 step / SMP cycle (bug)       1 step / 2 input clocks (hw)     bsnes: 1 step / 2 input clocks
//! DSP during SLEEP / STOP  Frozen by Spc::Run() (bug)     Continues running (hw)           Real hw: DSP runs independently
//! Cold DSP reg RAM ($00-7F)Configurable (zero/random)     Random on cold power-on          TopEmu: deterministic zero (U-1556)
//! ```
//!
//! *(Black-box note: snes9x is excluded from the contract per Epic #651 D1.)*
//!
//! ## 12. Fixture list (Stage 2 verification plan for #885 and #887)
//!
//! Implementation cuts (`#885` `top-sdsp` 32-step sequencer, `#887` APU
//! composition and canonical audio) must ship and pass all of the following
//! project-authored fixtures:
//!
//! 1. **`sdsp-smp-write-racing-echo-and-brr` (#885 / #887):** Runs an S-SMP
//!    program tightly timed to `T0..T31` that writes to (a) a BRR block byte
//!    immediately before and immediately after `V0:S3b` (`T25`) and `V0:S4`
//!    (`T31`), and (b) the active echo buffer word at `ESA*$100 + echoOffset`
//!    immediately before `Echo22` (`T22`), between `Echo22` and `Echo29` (`T29`),
//!    and after `Echo30` (`T30`). Expected result: writes before `T25`/`T31`
//!    alter the current sample's decoded BRR output while writes after take
//!    effect only on the next fetch; writes before `T22` feed the current FIR
//!    history; writes between `T22` and `T29` are overwritten by the `T29`/`T30`
//!    echo store when `ECEN == 0` and survive when `ECEN == 1`.
//! 2. **`sdsp-restore-mid-sample` (#885 / #887):** Drives 8 active voices with
//!    BRR playback, noise, pitch modulation, ADSR/GAIN envelopes, and active FIR
//!    echo; captures savestates at multiple irregular mid-sample steps (including
//!    `T0`, `T22`, `T25`, `T27`, `T29`, `T30`, and `T31`), restores each, and
//!    runs forward alongside an uninterrupted baseline. Expected result: bit-for-
//!    bit identical native S-DSP stereo pairs, `ENDX`/`OUTX`/`ENVX` readbacks,
//!    ARAM contents, and canonical 48 kHz `PcmBatch` digests.
//! 3. **`sdsp-edl-zero-and-code-overlap` (#885):** Enables echo writes
//!    (`FLG.5 = 0`) with `EDL = 0` and `ESA` pointing onto a sentinel ARAM page,
//!    then tests live `EDL` change mid-buffer (`EDL = 1 -> 2`) and `FLG.5`
//!    toggle between `T28` and `T29`. Expected result: `EDL = 0` overwrites
//!    exactly 4 bytes (`ESA*$100..+3`) every sample while leaving `+4` untouched;
//!    mid-buffer `EDL` change takes effect only after `echoOffset` wraps to `0`;
//!    toggling `FLG.5` between `T28` and `T29` writes Left (`+0..+1`) while
//!    skipping Right (`+2..+3`).
//! 4. **`sdsp-brr-wrap-invalid-shift-and-gaussian-overflow` (#885):** Plays
//!    crafted BRR blocks exercising all 4 filters (`0..3`), filter-accumulator
//!    16-bit clamp + 15-bit wraparound, invalid shifts `13..=15` (`-2048` vs `0`),
//!    and worst-case 4-tap Gaussian sums triggering 16-bit wrap on taps `0..2`
//!    plus 16-bit clamp on tap `3`. Expected result: exact bit-identical `OUTX`
//!    and stereo DAC outputs matching the §2–§3 integer formulas.
//! 5. **`sdsp-envelope-bent-gain-kon-delay-and-reg-override` (#885):** Exercises
//!    (a) `KON` 5-sample silence/pre-decode window and 2-sample polling cadence,
//!    (b) `KOFF` vs `KON` precedence and `FLG.7` live reset, (c) GAIN Bent
//!    Increase pre-clamp `$600` latch and Attack-to-Decay negative underflow,
//!    (d) `PMON` (including voice 0 ignored) and `NON` 15-bit LFSR sequence,
//!    (e) FIR taps `0..6` wrap + tap `7` clamp, and (f) writes to `ENDX`,
//!    `VxOUTX`, and `VxENVX` 1–2 steps before `S7`/`S8`/`S9`. Expected result:
//!    every register readback and output sample matches §1.3 and §4–§9.
//! 6. **`sdsp-canonical-48khz-rational-phase` (#887):** Generates 10,000+ native
//!    samples at both `32,040 Hz` (`267/400`) and `32,000 Hz` (`2/3`), splitting
//!    the run across arbitrary 1-sample and multi-frame boundaries. Expected
//!    result: exact frame count (`floor(N * 400 / 267)` / `floor(N * 3 / 2)`
//!    matching retained rational phase), zero phase drift, and identical 48 kHz
//!    `PcmBatch` digests regardless of split granularity.
//!
//! # Known unknowns
//!
//! - [U-1550] — SNES APU ceramic resonator frequency dispersion and thermal drift across board revisions.
//! - [U-1556] — Cold power-on ARAM and S-DSP register contents (`$6C` readback vs internal `$E0` reset latch).
//! - [U-1557] — S-DSP `FLG.6` mute ~37-sample analog DAC transient and per-board analog audio filtering.
//! - [U-1558] — Sub-step 3-slot (`3.072 MHz`) ARAM bus ordering between S-SMP and S-DSP within one step.
//! - [U-1559] — Canonical `32,040 -> 48,000 Hz` integer resampling kernel choice for ADR #869.
//!
//! # References
//!
//! 1. SourMesen (`Mesen2`), [Mesen2 at 20ba206cef5b](https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb)
//!    (SNES reference authority): `Core/SNES/DSP/Dsp.h:1–82`,
//!    `Core/SNES/DSP/DspTypes.h:1–99`, `Core/SNES/DSP/Dsp.cpp:1–424`,
//!    `Core/SNES/DSP/DspVoice.h:1–58`, `Core/SNES/DSP/DspVoice.cpp:1–396`,
//!    `Core/SNES/DSP/DspInterpolation.h:1–60`, `Core/SNES/Spc.cpp:154–172,375–390`.
//! 2. ares contributors, [ares at f14ca4059b78](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558):
//!    `ares/sfc/dsp/dsp.hpp:1–197`, `dsp.cpp:1–217`, `voice.cpp:1–165`,
//!    `brr.cpp:1–60`, `envelope.cpp:1–60`, `echo.cpp:1–128`,
//!    `gaussian.cpp:1–39`, `counter.cpp:1–48`, `misc.cpp:1–29`,
//!    `memory.cpp:1–98`; `ares/sfc/system/system.hpp:20,39`.
//! 3. Near / byuu, `bsnes v115` ([bsnes-emu/bsnes](https://github.com/bsnes-emu/bsnes)):
//!    32-step S-DSP sequencer, hardware Gaussian ROM table, and `32,040 Hz`
//!    APU sample rate (lineage shared with \[2]).
//! 4. MAME contributors, [MAME](https://github.com/mamedev/mame):
//!    `src/devices/sound/s_dsp.cpp` (nominal `24,576,000 Hz` / `32,000 Hz`
//!    S-DSP sound device).
//! 5. Shay Green (`blargg`) & Anomie (Brad Martin), *Anomie's S-DSP Reference*
//!    (with `jwdonal` updates) and `snes_spc` / `dsp_test` hardware measurements
//!    (32-step cycle table, BRR 15-bit wrap, Gaussian ROM table & wrap-clamp,
//!    ADSR/GAIN bent-mode & rate-counter tables, echo FIR wrap-clamp; archived on
//!    [SNESdev Wiki](https://snes.nesdev.org/wiki/S-DSP) and
//!    [SNESLab](https://sneslab.net/wiki/S-DSP)).
//! 6. Martin Korth (`nocash`), [Fullsnes — SNES Specifications](https://problemkaputt.de/fullsnes.htm)
//!    (S-DSP register map, BRR format, echo buffer, and hardware DAC notes).
//! 7. Tower of Power, [Epic #651](https://github.com/Tower-of-Power/topemu/issues/651)
//!    (binding decisions D1–D12), [Issue #852](https://github.com/Tower-of-Power/topemu/issues/852),
//!    [CLEAN-ROOM.md][clean-room], [ADR-0005][adr0005] §4, and
//!    [ADR-0013][adr0013].
//!
//! **Clean-room provenance (Stage 1 research, #852):** Authored by `gemini-4-neon`
//! after reading the cited Mesen2, ares, and public hardware references above. No
//! reference source code or emulator-only identifiers were copied; the 512-entry
//! `GAUSS` table and 32-entry rate/offset tables are hardware constants measured
//! from Sony S-DSP silicon. Per `docs/process/CLEAN-ROOM.md`, the Stage 1 author
//! (`gemini-4-neon`) may **NOT** implement `#873` (`top-spc700`), `#885`
//! (`top-sdsp`), or `#887` (SNES APU composition and open IPL).
//!
//! [adr0005]: ../../../docs/adr/0005-presentation-enhancement-integrity.md
//! [adr0013]: ../../../docs/adr/0013-debugger-stop-and-replay.md
//! [clean-room]: ../../../docs/process/CLEAN-ROOM.md
//! [U-1550]: ../../../docs/unknowns/U-1550-snes-apu-ceramic-resonator-rate-and-drift.md
//! [U-1556]: ../../../docs/unknowns/U-1556-snes-smp-aram-power-on-and-dsp-cold-regs.md
//! [U-1557]: ../../../docs/unknowns/U-1557-snes-sdsp-mute-dac-ramp-and-analog-output.md
//! [U-1558]: ../../../docs/unknowns/U-1558-snes-sdsp-mid-sample-smp-aram-phase-tiebreak.md
//! [U-1559]: ../../../docs/unknowns/U-1559-snes-sdsp-canonical-resampling-kernel-choice.md
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod dsp;

pub use dsp::{Aram, Dsp, SampleStems};
pub use voice::{EnvelopeMode, VoiceView, decode_brr_block};
