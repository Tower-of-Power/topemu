// SPDX-License-Identifier: MPL-2.0
//! Ricoh RF5C164(A) PCM sound generator (Sega 315-5476A), frame model
//! `pcm-g-v1`. Chip-byte and sub-68000 byte addresses are given explicitly;
//! \[Pn] keys resolve in the Claims table and References below.
//!
//! # Used in
//!
//! Mega Drive / Genesis with a Mega CD attachment. The Sub CPU reaches the
//! chip on the low lane at `$FF0000-$FF7FFF`; the Main CPU has no PCM port
//! and reaches it only by commanding the Sub or by CDC DMA destination 4.
//!
//! # Overview
//!
//! Eight voices fetch signed 7-bit samples from 64 KiB wave RAM at a
//! 384-input-clock frame (32,552.083333... Hz nominal), scale them by
//! per-channel ENV and PAN, sum per side, and clamp once per frame. The
//! implementation contract (C1-C8) anchors every open edge to Genesis Plus
//! GX (**G**), with ares (**A**) and BlastEm (**B**) as comparison; strict
//! mode stops where C6 says so. The held frame level enters the canonical
//! 48 kHz stream by exact time-weighted (box) averaging in
//! `crates/top-audio/src/pcm.rs`.
//!
//! # Register / port map
//!
//! ```text
//! Chip offset  Sub-CPU address   Access  Field
//! $0000        $FF0001           W       ENV (selected channel)
//! $0001        $FF0003           W       PAN: [3:0]=L gain, [7:4]=R gain
//! $0002-0003   $FF0005/$FF0007   W       FDL/FDH: 16-bit address step
//! $0004-0005   $FF0009/$FF000B   W       LSL/LSH: loop byte address
//! $0006        $FF000D           W       ST: start high byte (low byte 0)
//! $0007        $FF000F           W       CTRL: bit7 on/off; bit6=1 select
//!                                       channel [2:0], bit6=0 select bank [3:0]
//! $0008        $FF0011           W       CHOFF: bit n = channel n off
//! $0009-$000F  $FF0013-$FF001F odd      Reserved
//! $0010+2n     $FF0021+4n        R       Current wave address low/high
//! $0020-$0FFF  $FF0041-$FF1FFF odd      Reserved
//! $1000-$1FFF  $FF2001-$FF3FFF odd      Wave RAM byte, bank*4096+(a&$FFF)
//! $FF4000-$FF7FFF mirrors the 16 KiB CPU aperture (reserved by Sega)
//! ```
//!
//! # Behaviour and quirks
//!
//! ## Behaviour
//!
//! ### CPU interface and registers
//!
//! The sub-CPU accesses an 8-bit device on the low data lane. For chip offset
//! `a`, the odd-byte address is `$FF0001 + 2a`. An aligned word accesses
//! the same chip byte once through D7–D0. The chip drives only the lower byte. The sub-CPU
//! read value on the undriven upper lane is unresolved. See P1 and the readback divergence below.
//! `$FF4000–$FF7FFF` mirrors the 16 KiB CPU aperture and is reserved by Sega.
//! The main CPU has no direct PCM port. \[P1]
//!
//! ```text
//! | Chip offset | Sub-CPU byte address | Access | Field and effect | Evidence |
//! | `$0000` | `$FF0001` | W | ENV, unsigned 8-bit gain for the selected channel. | P2 |
//! | `$0001` | `$FF0003` | W | PAN, bits 3:0 left gain, bits 7:4 right gain, each unsigned. | P2 |
//! | `$0002`, `$0003` | `$FF0005`, `$FF0007` | W | FDL and FDH, low and high bytes of the unsigned 16-bit address step. | P2–P3 |
//! | `$0004`, `$0005` | `$FF0009`, `$FF000B` | W | LSL and LSH, low and high bytes of the 16-bit loop byte address. | P2 |
//! | `$0006` | `$FF000D` | W | ST, high byte of the start byte address. The low byte is zero. | P2 |
//! | `$0007` | `$FF000F` | W | CTRL. Bit 7 sets global sound on. Bit 6 selects the field written by this transaction. With 6=1, bits 2:0 select channel 0–7 and the wave bank is retained. With 6=0, bits 3:0 select wave bank 0–15 and the channel selection is retained. Bits 5:4 are unused. Bit 3 is unused for channel selection. | P2 |
//! | `$0008` | `$FF0011` | W, read value open | CHOFF. Bit `n` is channel `n` (bit 0 is channel 1, bit 7 is channel 8). The shared emulator reading is 0 playing and 1 stopping. That polarity is not printed in the appendix. Global sound enable takes precedence. | P2, P11 |
//! | `$0009–$000F` | `$FF0013–$FF001F` odd | Reserved | No documented chip register. | P2 |
//! | `$0010+2n`, `$0011+2n` | `$FF0021+4n`, `$FF0023+4n` | R | Current wave address, low then high, for channel `n=0…7`. Independent of CTRL channel select. | P2, P6 |
//! | `$0020–$0FFF` | `$FF0041–$FF1FFF` odd | Reserved | No documented chip register. | P2 |
//! | `$1000–$1FFF` | `$FF2001–$FF3FFF` odd | R/W with conditions | Byte `bank × 4096 + (a & $0FFF)` of external 64 KiB wave RAM. CPU bank selection does not affect channel fetch addresses. | P1–P2, P7 |
//! ```
//!
//! Sega directs CDC DMA to the wave data aperture only. The CD-drive
//! contract (prior discussion, destination 4) is the address rule: the gate address
//! register counts units of eight bus bytes, the initial wave offset is
//! `(register × 4)` modulo 4096 in the selected bank, and one wave byte
//! consumes two bus address positions. GPGX's cursor
//! `(DMA address × 4) & $0FFF` matches that offset. The ordering of a bank
//! write against an outstanding DMA beat remains a single-reference lead.
//! Bulletin #2's hardware wait of 18 source clocks is the RAM spacing rule.
//! A published PCM logic capture shows a sustained CDC strobe near 20 sub
//! clocks; that is the CDC side of the gate, not a replacement for the
//! 18-clock spacing. \[P7, P10]
//!
//! ### Playback state and timebase
//!
//! One stereo output frame takes 384 RF5C164 input clocks. At the nominal
//! 12.5 MHz used in Mega CD, that is 384 sub-CPU clocks, 1,536 50 MHz Mega CD
//! master ticks, or 30.72 µs. The exact nominal rate is
//! `12,500,000 / 384 = 32,552.083333… Hz`. The 8 channel slots are 48 input
//! clocks (3.84 µs) apiece, in channel order. PAL/NTSC selection on the host
//! does not change the PCM rate. \[P3–P4]
//!
//! A channel's playback address is an unsigned 16.11 byte coordinate in the
//! Mega CD's wave-RAM configuration. Treat the word `FDH:FDL` as raw 5.11
//! and add it once per active channel sample, modulo `2^27`. Fetch by the
//! integer address. `$0800` advances 1 byte and `$0400` advances 1 byte
//! every two slots of the same channel. FD=0 selects a stationary address.
//! The fractional bits do not select additional samples for interpolation.
//! \[P3, P5]
//!
//! Playback starts at byte `ST × 256` with fraction zero. ST programs the
//! next start and does not itself seek a playing channel. For comparison,
//! GPGX keeps enabled-channel addresses frozen during global suspend,
//! and rebases a disabled channel on CHOFF or an ST write. Starting from
//! a disabled channel therefore fetches ST before stepping. \[P2, P12] A fetch of `$FF`
//! reloads from `LSH:LSL` and reads the loop location. A marker crossed
//! between successive fetched addresses does not terminate playback. For
//! example, with FD=`$1000`, a lone odd-address marker is skipped by a
//! sequence starting on an even byte. Use distinct start, loop and
//! post-loop samples to expose first-sample and marker handling. \[P2–P5]
//!
//! For an executable comparison case, ares and GPGX output the loop
//! target on the marker slot, clear the fraction and leave the address
//! at the target until the following slot. A marker at the target
//! contributes zero in this model. These edge choices are reference
//! expectations under U-0022.
//! The manual specifies reloading and rereading, with no guaranteed
//! serial-output timing or double-marker result. \[P5, P12]
//!
//! ### Address reads, wave writes and reset
//!
//! The current address exposes integer bits 15:0 only. Read the two bytes
//! through separate accesses. Sega gives no atomic latch protocol, and its
//! PCM appendix asks for at least five cycles after a wave-RAM access for
//! correct pointer data. For diagnostics, read high–low–high and retry if
//! the high byte changes. Use a stable rate and avoid a loop edge when using
//! that sequence as a coherence check. The precise sampling edge and any
//! internal latch remain open. \[P6, P12]
//!
//! Bulletin #2 is the Mega CD rule. The appendix table it replaces is in
//! the third column so the old 16/384/48 numbers are not implemented.
//!
//! ```text
//! | Access | Mega CD rule (bulletin #2) | Superseded appendix table | Evidence |
//! | CPU wave read | Impossible while sounding and while suspended. Blocked-read bus data is unresolved. | Impossible while sounding, Possible while suspended. | P7, P11 |
//! | CPU wave write | While sounding, 18 source clocks or more between writes (1.44 µs). The translated notes say "more than 18". Writing the bank being played is allowed. While suspended, Impossible. | 16 source clocks or more while sounding. Possible while suspended. | P7 |
//! | CPU internal parameter write, `$0000–$0008` | While sounding, 385 source clocks or more (the translated notes say "more than 385"). While suspended, 49 source clocks or more. | 384 while sounding and 48 while suspended, and the appendix names only `$0008`. | P7 |
//! | CPU parameter read | Write-only. Current-address registers use their separate read interface. | Same. | P2, P6–P7 |
//! | CDC wave write | Hardware waits 18 source clocks. Wave data aperture only. Suspended external writes are Impossible, and the retention warning applies whenever CTRL bit 7 is off. | Not given as a separate CDC row. | P7 |
//! ```
//!
//! Treat documented spacing as a minimum for software, independent of the
//! CPU instruction's base cost. Software guidance warns about two consecutive
//! bus beats within a longword transfer and asks for more than 30 µs after
//! switching global sound before touching PCM RAM. The documentation does
//! not predict whether each too-early write is delayed, dropped or replaces a
//! pending write. BlastEm offers a comparison model with one pending byte,
//! an active write opportunity every 16 PCM input clocks and an earlier
//! opportunity during suspend. It applies parameter writes immediately.
//! The fetched address, accepted write address, bank capture and result of a
//! same-byte read/write race at every phase require testing. \[P7, P10–P12]
//!
//! Comparison reset state is global sound off, bank/channel select zero,
//! pointer and ENV/FD/LS/ST all zero, and silence. GPGX and ares initialize
//! their wave arrays to zero. That is an emulator initialization choice for
//! external RAM. Reset PAN and CHOFF, retained RAM on warm reset and reset
//! scope are unresolved. GPGX models PAN=`$FF` and all channels off. ares
//! models PAN=0 and all channels off. MiSTer models PAN=`$FF` and all
//! channel-off bits clear. \[P8, P12]
//!
//! ### Digital mix and board audio
//!
//! `$FF` is the loop marker and is not a sample. Seven bits give the
//! magnitude. The sign-bit reading shared by GPGX, ares, BlastEm, jgenesis,
//! MiSTer and MAME is: bit 7 set means positive. Under that reading both
//! `$00` and `$80` are zero, `$7F` is −127 and `$FE` is +126.
//! PicoDrive inverts the sign. The same figure draws a scale of 0, 127 and
//! 253. That scale is not a second official definition of the sign bit.
//! Reconciling it is U-0231.
//! \[P5, P9]
//!
//! The documented datapath multiplies the wave byte by ENV, then by the
//! side's PAN value, then adds or subtracts into the sum, then limits.
//! The diagram does not print a shift count. Its channel product is wider
//! than the 16-bit sum. GPGX, ares and BlastEm arithmetically shift a
//! signed product by 5. jgenesis, MAME, MiSTer and PicoDrive shift the
//! magnitude product by 5 and then apply the sign. For ENV=31 and
//! PAN=`$01`, the magnitude path yields 0 for both `$81` and `$01`.
//! The signed shift yields 0 for `$81` and −1 for `$01`. That pair is
//! a comparison probe. Accumulate all eight contributions per side.
//! \[P9]
//!
//! The limiter prose names the endpoints `$FFFF` and `$0000`. That is
//! not the wording of a signed clamp to −32768…32767. GPGX and BlastEm
//! clamp a signed sum to that range once per frame. Use the clamp only as
//! that comparison profile. The shift, the rail codes and the saturation
//! order are U-0231.
//! The RF5C164 manual expressly supports a 16-bit serial DAC. \[P9, P12]
//!
//! ```text
//! | Board / output profile | Known path | Gain and filter evidence |
//! | Model 1 export 837-8952 main + 837-8953 sub | PCM → LC7881 on sub board → analogue low-pass → stereo sum. CD-DA passes through LC7883. The block diagram shows the mixed line-out low-pass at 20 kHz and an external mix input. [P13] | Absolute PCM/CD-DA gain and PCM reconstruction transfer at the jacks remain open. |
//! | Model 2 original 002 schematic / parts list | Separate PCM and CD-DA conversion. IC202 LC78815M for PCM and IC201 LC7883KM for CD-DA. Line-out mixes PCM and CD sound and accepts the mixing input. [P14] | Component revisions and expansion-output response require profiling. A published jgenesis option uses a second-order 7.97 kHz PCM low-pass as an emulation setting. [P15] |
//! | Later Model 2 Funai and Sony, CDX/Multi-Mega, Wondermega M1, Wondermega M2/X'Eye, Aiwa CSD-GM1, LaserActive PAC-S1/S10 | Keep their identities selectable independently of the digital clock and channel model. [P14, P16] | No complete calibrated PCM/CD-DA gain and filter table located. Treat unmeasured profiles as uncalibrated and preserve an independent PCM stream. |
//! ```
//!
//! Carry independent PCM and CD-DA source streams through their own
//! reconstruction/filter and gain stages to a selected output mix, with
//! CD-DA fader handling owned by the CD path. Keep host FM/PSG routing and
//! the external mixing cable explicit when comparing hardware. Record board
//! and revision, output jack, mixer inputs and fader setting with a
//! measurement. The 16-bit PCM DAC interface alone does not determine the
//! two source levels at the output. MAME's 0.50 PCM route and GPGX's
//! percentage setting are reference comparison values. \[P13–P16]
//!
//!
//! ## M1c implementation contract
//!
//! Added 2026-12-10 for milestone M1c of the
//! Mega CD plan.
//! The sections above record what the documents and references say. This
//! section picks one behaviour for every point they leave open, so the chip
//! can be implemented without reopening reference source. It follows the
//! reference rule in `CLEAN-ROOM.md`:
//! Genesis Plus GX (**G**, `core/cd_hw/pcm.c` and `scd.c` at `2499cd3e`) is
//! the contract, ares (**A**, `ares/md/mcd/pcm.cpp` at archived ares reference
//! `f14ca405`) and BlastEm (**B**, `rf5c164.c` at `1935a966`) are the
//! comparison. Every adopted row keeps its unknown. Strict mode stops where
//! the table says so. The non-strict profiles (`msu-md-physical-nonstrict-v3`,
//! `mcd-cd-boot-nonstrict-v3`) use the adopted behaviour, and both profile
//! identities include the PCM contract version `pcm-g-v1`.
//!
//! ### C1. Timebase
//!
//! - One output frame is **1,536 CD edges** (384 Sub clocks). Frame *k*
//!   starts at CD-domain edge *k* × 1,536 counted from the CD epoch at
//!   power-on. The divider phase against the Sub clock at power-on is not
//!   known (U-0022, U-0121). The contract uses phase 0. That puts every
//!   frame start on a Sub clock edge.
//! - Frame *k* is computed **at its start edge** from the chip state that
//!   includes every register, CHOFF, CTRL and wave-RAM effect strictly
//!   before that edge. An effect at exactly the edge applies after frame
//!   *k* is computed (ADR-0002 §3.2, same-time sample sees the pre-change
//!   value). G applies a write at exactly the boundary before the frame
//!   (its ceiling sync, `pcm.c:236–243`). The two differ only for a
//!   coincident edge.
//! - Frame *k*'s output level is held from its start edge until frame
//!   *k*+1 starts (zero-order hold).
//! - The model is **frame-granular**. All eight channels fetch and advance
//!   in one step per frame, in channel order 0–7. The hardware's 48-clock
//!   channel slots (P4) are not modelled separately. A register write
//!   between two slots of the same frame therefore takes effect for every
//!   channel at the next frame. This is G and A (`pcm.c:130–195`;
//!   `pcm.cpp:18–46`, `consensus`). B models slots. Slot timing is
//!   U-0022.
//! - With global sound off (CTRL bit 7 = 0), no frame is computed. Channel
//!   addresses freeze and the output level is 0 from the next frame start
//!   (G `pcm.c:201–210`, A `pcm.cpp:22`, `consensus`).
//!
//! ### C2. Frame computation
//!
//! For each channel *n* = 0..7 whose CHOFF bit is 0, in order:
//!
//! 1. `b` = wave byte at `(addr >> 11) & $FFFF`. `addr` is the 27-bit
//!    unsigned address register.
//! 2. If `b = $FF`: set `addr = LS << 11` and set `b` to the wave byte at
//!    `LS`. Otherwise add `FD` to `addr` modulo 2^27.
//! 3. If `b` is still `$FF`, the channel adds nothing this frame.
//! 4. Otherwise `v = b & $7F` when bit 7 is set and `v = −(b & $7F)` when it
//!    is clear.
//! 5. `L += floor(v × ENV × (PAN & $F) / 32)` and
//!    `R += floor(v × ENV × (PAN >> 4) / 32)`. Floor is an arithmetic shift
//!    right by 5 of the signed product.
//!
//! Then clamp `L` and `R` to −32,768..32,767 once. The result is the
//! frame's 16-bit stereo level. (G `pcm.c:136–185`, A `pcm.cpp:23–40`,
//! `consensus` for steps 1–5 and the clamp. Sign polarity is P5
//! `consensus`. The shift is P9's signed-shift profile, U-0231.)
//!
//! A applies a further 10-bit quantization after the clamp
//! (`pcm.cpp:42–44`). G and MAME keep 16 bits (P9). The contract keeps 16
//! bits. A digital-out variant with DAC quantization is a board-profile
//! question (U-0232).
//!
//! Hand-checked vectors for tests, all with one channel enabled:
//!
//! ```text
//! | `b` | ENV | PAN | L | R |
//! | `$81` | 31 | `$01` | 0 | 0 |
//! | `$01` | 31 | `$01` | −1 | 0 |
//! | `$FE` | 255 | `$F0` | 0 | 15,060 |
//! | `$7E` | 255 | `$0F` | −15,061 | 0 |
//! | `$80` or `$00` | any | any | 0 | 0 |
//! ```
//!
//! Eight channels of `$FE`, ENV 255, PAN `$FF` sum to 120,480 per side and
//! clamp to 32,767.
//!
//! ### C3. Registers
//!
//! Writes use the chip offset `a = (A >> 1) & $1FFF` of an odd Sub byte
//! address or of a word (§C5). "Selected" means the channel chosen by the
//! last CTRL write with bit 6 set.
//!
//! ```text
//! | `a` | Write effect | Evidence |
//! | `$00` | ENV of the selected channel. | G `pcm.c:260–265`, A `pcm.cpp:74–76`, `consensus` |
//! | `$01` | PAN of the selected channel. | G `:267–272`, A `:78–80` |
//! | `$02`, `$03` | FD low, high byte. | G `:274–286`, A `:82–88` |
//! | `$04`, `$05` | LS low, high byte. | G `:288–300`, A `:90–96` |
//! | `$06` | ST of the selected channel. If that channel is off, also `addr = ST << 19` (byte `ST × 256`, fraction 0). A playing channel is not moved. | G `:302–313`, A `:98–101` |
//! | `$07` | Bit 6 = 1: select channel `data & 7`, keep bank. Bit 6 = 0: select bank `data & $F`, keep channel. Every CTRL write sets global sound on/off from bit 7. | G `:315–331`, A `:103–110` |
//! | `$08` | CHOFF. Bit *n* = 1 turns channel *n* off and sets its `addr = ST << 19`. This happens on every write with the bit set, including for a channel that was already off. Bit *n* = 0 turns it on without moving `addr`. | G `:333–348`, A `:112–117`, `consensus`. B restarts only on a change (P10). |
//! | `$09–$0F`, `$10–$1F`, `$20–$FFF` | No effect. | G `:350–354`, A (no case), `consensus` |
//! | `$1000–$1FFF` | Wave byte `bank × $1000 + (a & $FFF)`. | G `:250–255`, A `:65–68` |
//! ```
//!
//! ```text
//! | `a` | Read result | Evidence |
//! | `$10 + 2n` | Bits 7–0 of channel *n*'s integer address (`addr >> 11`). | G `pcm.c:381–393`, A `pcm.cpp:54–59`, `consensus` |
//! | `$11 + 2n` | Bits 15–8 of the same. | same |
//! | `$1000–$1FFF` | Wave byte in the selected bank, at any time, sounding or not. Strict mode stops (C6). | G `:374–378`, A `:49–52`, `consensus` against bulletin #2 (P7) |
//! | any other | `$FF`. | G `:395–396`, A `:61`, `consensus` |
//! ```
//!
//! Address reads are not latched. Each byte is sampled at its own access.
//!
//! ### C4. Reset
//!
//! ```text
//! | Event | PCM effect | Evidence |
//! | Power-on | ENV, FD, LS, ST and `addr` zero for every channel. **PAN `$FF`** for every channel. All channels off. Global sound off. Bank 0, channel 0. Wave RAM all `$00`. Output level 0. | G `pcm.c:51–74` (single-source for PAN `$FF`; A uses 0, MiSTer `$FF`, P8). Wave RAM zero is G/A `consensus` as an initialization choice. |
//! | Sub peripheral reset (RES0, `$FF8001` bit 0 written 0) | Same as power-on, wave RAM included. | G `scd.c:833–839` → `scd_reset(0)` → `pcm_reset`, `single-source`. A resets only the drive on RES0 (`mcd.cpp:221–226`). U-0220. Strict mode keeps its existing RES0 stop. |
//! | SRES, forced gate reset, front-panel reset | No PCM effect. | G resets PCM only through `scd_reset` (power-on or RES0). `crates/top-core/src/mcd/mod.rs`. |
//! ```
//!
//! ### C5. CPU bus
//!
//! - **Main has no PCM path** (P1 `official`). Main reaches PCM only by
//!   commanding the Sub or by CDC DMA destination 4.
//! - **Sub window.** Low-20-bit addresses `$F0000–$F7FFF`. Chip offset
//!   `(A >> 1) & $1FFF`, so the 16 KiB CPU image repeats once at
//!   `$F4000` (P1). G `scd.c:529,648`, B mask `$3FFF` on
//!   `$FF0000–$FF7FFF` (`segacd.c:1635`), `consensus`.
//! - **Odd-byte access** reaches the chip. **Word access** reaches the chip
//!   through D7–D0. A word read returns `$00` in D15–D8 (G `scd.c:645–652`,
//!   `single-source`, U-0230). A word write uses D7–D0.
//! - **Even-byte read** does not reach the chip. Non-strict returns the
//!   Sub's open-bus value: the corresponding byte of its last prefetched
//!   instruction word (G `scd.c:44–60`, `single-source`). Strict stops with
//!   U-0230. **Even-byte write** has no effect.
//! - **Bus timing.** An ordinary Sub cycle with no added wait. G and A add
//!   none, `consensus`. The bulletin #2 spacing rules are enforced only as
//!   strict stops (C6).
//! - **CDC DMA destination 4** keeps the CD-drive contract (`crates/top-core/src/mcd/cdd.rs`)
//!   (offset `(register × 4) mod 4096`). Each beat writes into the bank
//!   selected **at that beat's effect** and wraps inside the 4 KiB bank
//!   (G `pcm.c:399–425`, `single-source` for bank-at-beat, P10).
//!   A coincident Sub CTRL bank write commits **before** the DMA beat, so
//!   that beat uses the new bank. This is the deterministic scheduling
//!   policy of this implementation, not a measured silicon ordering; the
//!   hardware ordering remains unknown (U-0230, P10).
//!
//! ### C6. Strict stops
//!
//! All are `Unknown::PcmWave` with evidence U-0230,
//! taken before the access's effect and replayable from the cut.
//! "Clocks" are Sub clocks (4 CD edges), measured between the effect edges
//! of the two accesses.
//!
//! ```text
//! | Trigger | Bulletin #2 rule (P7) |
//! | Any Sub wave-RAM read | Impossible while sounding and while suspended. |
//! | Sub wave-RAM write while global sound is off | Impossible while suspended. |
//! | Sub wave-RAM write less than 18 clocks after the previous Sub wave write, sound on | At least 18 clocks. |
//! | Register write (`$00–$08`) less than 385 clocks after the previous one, sound on, or less than 49 clocks with sound off | At least 385 / 49 clocks. |
//! | Even-byte read; word read sampling D15–D8 | Undriven lane. |
//! ```
//!
//! Non-strict accepts all of these immediately with the C2/C3 results.
//! H2/M1e traces record how often a driver or the BIOS hits each one, so
//! the cost of a later timing model can be judged.
//!
//! ### C7. Output into the canonical 48 kHz stream
//!
//! ADR-0005
//! requires integer synthesis, filtering and rate conversion into one
//! signed 16-bit stereo stream on a 48,000 Hz grid anchored at power-on.
//!
//! - **PCM stem.** The CD island publishes each frame's level change at the
//!   frame's start edge to the MD mixer, the same way it already publishes
//!   the CD-DA level (`MdMachine::restore_cdda`). The PCM is a separate
//!   mixer input and a separate `AudioTap` stem.
//! - **Rate conversion.** For grid interval *n* (from grid tick *n*−1 to
//!   grid tick *n*, ADR-0005 grid times in MD ticks), the PCM input is the
//!   **time-weighted mean** of the held PCM level over that interval. Use
//!   exact rational durations. The NTSC CD-edge length is 567/176 MD
//!   ticks and the PAL one is 4,987,821/1,562,500. Scale both durations by
//!   the denominator so the sum is an integer, then floor-divide once by
//!   the scaled interval length. Same-time ordering follows ADR-0002 §3.2.
//!   The PCM output rate (32,552.08 Hz) is below the grid rate, so an
//!   interval holds at most two PCM levels. A box mean is used instead of
//!   point sampling. Point sampling a 32.55 kHz hold on a 48 kHz grid
//!   folds images into the audible band, for example a 10 kHz tone's image
//!   at 42.55 kHz folds to 5.45 kHz at about −14 dB. The box mean attenuates
//!   that image to about −32 dB. The filter choice is ours (ADR-0005 allows
//!   it). G uses band-limited steps (blip_buf), `pcm.c:191–192`.
//! - **Level.** PCM and CD-DA enter the expansion sum at unity: 16-bit
//!   full scale in, 16-bit full scale out, added to the MD mix before the
//!   single final saturation that `MdMixer` already performs. G's defaults
//!   mix PCM and CD-DA at 100% each (`libretro/libretro.c:1041–1042`,
//!   `pcm.c:187–189`, `single-source`). Level relative to FM/PSG and the
//!   board low-pass are U-0232 and U-0007. A host-side PCM volume setting is
//!   presentation only and never part of the canonical stream (ADR-0005).
//! - **Mixer history is state.** The partial interval sum and the last held
//!   level are saved and restored with the mixer. A load continues the
//!   stream sample for sample.
//!
//! ### C8. State
//!
//! Per channel: ENV, PAN, FD, LS, ST (8-bit), `addr` (27-bit). Chip: global
//! on, bank, selected channel, CHOFF mask, held output level, next frame
//! edge. Strict-only bookkeeping: effect edges of the last Sub wave write and
//! the last register write. RAM: the existing 64 KiB `wave` block. Mixer:
//! the PCM interval sum and held level. Validation on load rejects
//! `addr ≥ 2^27`, bank > 15, channel > 7 and a next frame edge that is not
//! a multiple of 1,536 or is behind the cut.
//!
//! ### C9. Tests
//!
//! ```text
//! | # | Test | Discriminator |
//! | R1 | C2 vectors through a real frame, each channel alone, then eight full-scale channels. | Magnitude-shift profile fails `$01` vs `$81`. A missing clamp fails eight channels. |
//! | R2 | Loop: marker at ST, single skipped odd marker with FD = `$1000`, marker run, LS pointing at a marker. Read the address bytes each frame. | Advancing on the marker frame fails. |
//! | R3 | ST write to a playing channel and to a stopped one. CHOFF rewrite of an already-off channel after an `addr` read. | Rebasing a playing channel fails. |
//! | R4 | Global off freezes addresses and outputs 0 from the next frame. On again resumes from the frozen address. | |
//! | R5 | A register write at a frame's start edge and one CD edge before it. | The two must differ by exactly one frame. |
//! | R6 | Power-on and RES0 state, including PAN `$FF` and wave RAM cleared by RES0. SRES and front-panel reset leave everything unchanged. | |
//! | R7 | Sub lanes: odd/even byte, word, longword, the `$F4000` mirror, register reads `$FF`, word read high byte `$00`. | |
//! | R8 | Strict: each C6 trigger stops before effect and replays from the cut. Non-strict: the same program completes. | |
//! | R9 | CDC destination 4 into the live chip while a channel plays from another bank. Bank change between two DMA beats. | |
//! | R10 | Mixer: a constant PCM level gives exactly that level on the grid. A one-frame pulse gives the hand-computed box weights for NTSC and PAL. Save/load mid-interval continues the stream byte for byte. | Point sampling fails the pulse test. |
//! | R11 | Exact-cut gate on R1–R10 (Play vs Global Exact at every exclusive cut). | |
//! ```
//!
//! Counters for the cost report: frames computed, channel fetches, Sub PCM
//! accesses, DMA beats into wave RAM.
//!
//!
//! ## Claims, citations and confidence
//!
//! The manual page numbers below are the printed pages. The PCM appendix
//! starts its own numbering.
//!
//! ```text
//! | Key | Claim scope | Citation | Confidence |
//! | P1 | CPU aperture, mirroring, low lane | Sega Mega-CD Hardware Manual <https://segaretro.org/images/5/51/Mega-CD_Hardware_Manual.pdf>, pp. 14–15, 19–20 (system address maps and register windows); Sega technical bulletins <https://segaretro.org/images/2/2e/Sega-CD_Technical_Bulletins.pdf>, translated PCM notes p. 7 | `official` |
//! | P2 | Chip address map, register fields, banks, ST and LS. CHOFF bit-to-channel map only | Sega RF5C164 appendix <https://github.com/MiSTer-devel/MegaCD_MiSTer/blob/a3a3da81d04b22533def34f26eb9d748be9d2d0c/docs/MCDHardware_Manual_PCM_Sound_Source.pdf>, §§4-1–4-4 pp. 6–10 | `official` for the map. 0=play / 1=stop is `consensus`, not printed on those pages |
//! | P3 | Fractional step, 12.5 MHz source, sequential channel accumulation | Sega RF5C164 appendix §§4-3, 4-8 pp. 9–10, 13; Sega PCM frequency bulletin and PAL conversion notes in technical bulletins | `official` |
//! | P4 | Divide by 384, 48-clock slot and nominal rates derived from it | Sega RF5C164 appendix §§4-5, 4-8, 7 pp. 11, 13, 18–22; ref: BlastEm@1935a96634f8:rf5c164.c:27–51,73–204; ref: GPGX@2499cd3e:core/cd_hw/pcm.c:40–48,215; ref: jgenesis@c00da91e:backend/segacd-core/src/rf5c164.rs:10–19 | `consensus` |
//! | P5 | Marker, sign bit and re-read | Sega RF5C164 appendix §§4-3, 4-9 pp. 9, 14. Fetch-only marker handling in ref: GPGX@2499cd3e:core/cd_hw/pcm.c:135–176 and ref: ares@1875ec6ec4:ares/md/mcd/pcm.cpp:18–40. Sign polarity also in BlastEm, jgenesis, MiSTer and MAME; PicoDrive inverts it. | `official` for `$FF` and the re-read. Sign polarity is `consensus` of those six. The 0/127/253 scale is U-0231 |
//! | P6 | Integer readback and five-cycle guidance | Sega RF5C164 appendix §4-7 p. 12; ref: Krikzz@20c883bc:mcd-verificator/src/pcm.c:154–157,309–318 | `official` |
//! | P7 | Access and spacing rules | Sega technical bulletin #2 correction of appendix p. 11; translated PCM notes pp. 7–8; appendix §§4-5–4-7 and 7 pp. 11–12, 18–22 as the table bulletin #2 replaces; Sega hardware manual p. 62 | `official`. Implement bulletin #2, not the replaced 16/384/48 row |
//! | P8 | Shared reset fields and differing initial PAN, mask and RAM | ref: GPGX@2499cd3e:core/cd_hw/pcm.c:51–70; ref: ares@1875ec6ec4:ares/md/mcd/pcm.cpp:122–126; ref: MiSTer@a3a3da81:rtl/MCD/PCM.vhd:112–124,218–225 | `consensus` for zeroed digital fields shared above, `unknown` for differing fields and RAM retention |
//! | P9 | Multiply order, pan assignment, limiter and 16-bit DAC compatibility | Sega RF5C164 appendix §§1, 3, 4-3, 4-8 pp. 1, 4, 10, 13; magnitude path in ref: jgenesis@c00da91e:backend/segacd-core/src/rf5c164.rs:172–200 and ref: MiSTer@a3a3da81:rtl/MCD/PCM.vhd:245–269; signed shift in ref: GPGX@2499cd3e:core/cd_hw/pcm.c:162–185 | `official` for multiply, pan nibbles, add/subtract and the `$FFFF`/`$0000` labels. `>> 5` and signed saturation are comparison profiles. Rails are U-0231 |
//! | P10 | Comparison models for pending writes and DMA addressing | ref: BlastEm@1935a96634f8:rf5c164.c:56–91,118–148,178–185,232–239; ref: GPGX@2499cd3e:core/cd_hw/pcm.c:399–427. The offset formula is the CD-drive destination-4 contract (prior discussion) | `single-source` for the pending byte and for bank-versus-DMA order. The initial cursor matches the CD-drive contract |
//! | P11 | CPU bus visibility divergences | ref: GPGX@2499cd3e:core/cd_hw/scd.c:526–537,645–652 and pcm.c:358–396; ref: ares@1875ec6ec4:ares/md/mcd/{bus-internal.cpp:38–41,111–114,pcm.cpp:48–62}; ref: jgenesis@c00da91e:backend/segacd-core/src/rf5c164.rs:227–246,275–304 | `single-source` each |
//! | P12 | Open digital edges | U-0022; see divergences and phase tests below | `unknown` |
//! | P13 | Model 1 signal path | Sega Mega-CD Maintenance Manual Export Rev A, §2 block diagram and sub-board schematic, archive ID `segaretro-mega-cd-official-mcd-maintenancemanual-export-reva` | `official` |
//! | P14 | Model 2 signal path and variant evidence | Sega CD II / Mega CD II Service Manual 002 and supplements <https://consolemods.org/wiki/images/2/27/Model_2_Sega_CD_Service_Manual_and_Supplements.pdf>, specifications, schematic and parts list | `official` |
//! | P15 | Emulator audio settings | jgenesis changelog <https://github.com/jsgroth/jgenesis/blob/c00da91eaf406d7bef8775a498646b2e2db51d6c/CHANGELOG.md>, 7.97 kHz option; ref: MAME@812ca344:src/mame/sega/megacd.cpp:304–307; ref: GPGX@2499cd3e:core/cd_hw/pcm.c:187–189 | `single-source` each |
//! | P16 | Limits of board calibration | P13–P15 and MDFourier recording index <https://junkerhq.net/MDFourier/> | `unknown` |
//! ```
//!
//!
//! ## Divergences
//!
//! - **Rate.** The Sega frequency bulletin prints 32.604 kHz and identifies
//!   the 12.5 MHz input clock (`official`). A divider of 384 gives 32.552083…
//!   kHz (`consensus`, P4). Preserve the integer divider in the scheduler.
//! - **Marker and start order.** ares and GPGX use the loop sample in the
//!   marker frame, clear the fraction, and leave the address at the target
//!   until the following slot. MAME re-reads on that slot and then adds FD
//!   before the next sample. BlastEm retains
//!   the previous sample on the marker slot and loads LS on the next slot.
//!   jgenesis preserves incremented fractional bits across the loop jump and
//!   preloads the initial sample on enable. MiSTer reloads before the second
//!   fetch and advances on that channel slot. Test consecutive markers and
//!   differing samples on either side of the target. Each disputed result is
//!   `single-source`. See P5, P12 and ref: BlastEm@1935a96634f8:rf5c164.c:94–136;
//!   ref: jgenesis@c00da91e:backend/segacd-core/src/rf5c164.rs:98–170,400–410;
//!   ref: MiSTer@a3a3da81:rtl/MCD/PCM.vhd:228–269.
//! - **Global off and readback.** Historical Krikzz clocking test expects
//!   nonzero address values after globally suspending with channels enabled.
//!   GPGX and ares freeze enabled-channel pointers while off. MiSTer
//!   periodically reloads ST in global-off slots. For individually disabled
//!   channels, ares/GPGX rebase on CHOFF or ST write, BlastEm can wait for a
//!   channel slot, and jgenesis reads ST directly. Run the historical test on
//!   hardware before using its values as a golden. \[P8, P11–P12]
//! - **Pan, truncation and DAC.** Official PAN is low nibble left. BlastEm
//!   routes that nibble right. jgenesis, MAME, MiSTer and PicoDrive shift
//!   the magnitude, then apply the sign. GPGX, ares and BlastEm shift a
//!   signed product. Neither shift is printed on the diagram. ares
//!   reduces precision and amplitude with post-clamp bit shifts, while
//!   MAME's RF5C164 device preserves 16-bit precision and still clamps.
//!   MAME's related RF5C68 takes a separate 10-bit path. PicoDrive negates
//!   a sample whose sign bit is set. \[P9] Ref: BlastEm@1935a96634f8:
//!   rf5c164.c:152–168,187–199; ref: ares@1875ec6ec4:ares/md/mcd/pcm.cpp:33–45;
//!   ref: MAME@812ca344:src/devices/sound/rf5c68.cpp:64–70,137–196.
//! - **Access.** ares and GPGX allow CPU wave reads while sounding. BlastEm
//!   returns `$FF` and jgenesis returns zero during sound-on. jgenesis
//!   exposes a synthesized enabled mask at CHOFF and zero for unused
//!   offsets. The chip manual documents no such CHOFF readback. GPGX
//!   zero-extends a word read and gives an open-bus value for an upper-only
//!   read. Board-level undriven and overlapping access values are unsettled.
//!   \[P1, P7, P11–P12]
//! - **RF5C68A and alternate memory.** The RF5C164 appendix also shows a
//!   RAMAX configuration for 1 Mbit MROM, which moves the step binary point
//!   one bit. RF5C68A is a sibling reference. The Mega CD wave RAM uses the
//!   two 32 KiB selects and the no-RAMAX address arithmetic. \[P2–P3, P7, P12]
//!
//!
//! ## Test plan
//!
//! ```text
//! | Coverage | Test and observable |
//! | Wave bank and address step | The historical mcd-verificator PCM RAM/clocking source <https://github.com/krikzz/MEGA-PRO/blob/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/src/pcm.c#L398-L525> has separate developer probes for these behaviours. Invoke the individual probes because the PCM lab entry loops before reaching them. The default entry point <https://github.com/krikzz/MEGA-PRO/blob/20c883bc043da2cfed0a5c3a1c93275140283504/mcd-verificator/src/main.c#L24-L47> leaves the PCM calls disabled. Confirm the probe on NTSC hardware and log compiler/timing. |
//! | Lanes, banks, register reads and reset | New Mode 1 probe. Sweep all 16 banks, both halves of the 68000 bus, word and longword transfers and the reserved mirror. Measure write/no-write and returned high/low bytes with known previous bus values. Record all eight pointers around suspend, channel-off and reset. |
//! | Address/loop timing | New Mode 1 probe. FD=`$0000`, `$0001`, `$0400`, `$0800`, `$1000`, `$FFFF`. Include `$FFFF→$0000` wave wrap, a marker at ST, a skipped single marker, a run of markers, and LS pointing to a marker. Capture address bytes and serial DAC together. Compare sound-on/off resume with CHOFF retrigger. |
//! | Arbitration | Sweep sub-CPU writes phased against the 384-clock frame, including strides 15/16/17/18 and 47/48/49, and allowed vs underspaced command writes. Probe identical-time fetch/write, inactive versus active bank, selector changes, and CDC DMA bus beats. Existing MiSTer hardware captures <https://github.com/MiSTer-devel/MegaCD_MiSTer/tree/a3a3da81d04b22533def34f26eb9d748be9d2d0c/docs/mcd%20logs> give independent RAM bus traces for write and loop cases. |
//! | Digital level and clipping | Generate signed pairs, zero codes, all ENV/PAN extremes, per-side isolation and mixed-sign eight-channel sums. Capture the DAC serial stream for exact LSB, rail and channel order. Input clocks and LRCLK provide the sample-rate measurement. |
//! | Analogue profile | Run the 240p Test Suite PCM and CD-DA sweeps and compare MDFourier <https://junkerhq.net/MDFourier/> captures after checking board, jack and normalization. Add source-isolated known-amplitude references for absolute gain and combined clipping. See test ROM census §2.3 and §6. |
//! ```
//!
//!
//! # Known unknowns
//!
//! - U-0230 — PCM bus timing, retention and reset (spacing enforcement, undriven upper lane, bank-at-DMA-beat ordering, warm-reset retention).
//! - U-0231 — mix shift (`>>5` signed vs magnitude), limiter rails, and the sign-figure scale reconciliation.
//! - U-0232 — per-board PCM versus CD-DA gain and reconstruction filtering; also U-0007 (MD analog audio per board).
//! - U-0022 — RF5C164 internals vs RF5C68A: loop/address edges, slot timing, sibling DAC width.
//!
//! # References
//!
//! 1. **P1** — Sega Mega-CD Hardware Manual pp. 14-15, 19-20; Sega technical bulletins, translated PCM notes p. 7. CPU aperture, mirroring, low lane; `official`.
//! 2. **P2** — [Sega RF5C164 appendix](https://github.com/MiSTer-devel/MegaCD_MiSTer/blob/a3a3da81d04b22533def34f26eb9d748be9d2d0c/docs/MCDHardware_Manual_PCM_Sound_Source.pdf), §§4-1-4-4 pp. 6-10. Chip map and fields `official`; CHOFF 0=play/1=stop is `consensus`, not printed.
//! 3. **P3** — RF5C164 appendix §§4-3, 4-8; Sega PCM frequency bulletin and PAL conversion notes. Fractional step and 12.5 MHz source; `official`.
//! 4. **P4** — RF5C164 appendix §§4-5, 4-8, 7; BlastEm `rf5c164.c:27-51,73-204` at `1935a96634f8`; GPGX `pcm.c:40-48,215` at `2499cd3e`; jgenesis `rf5c164.rs:10-19` at `c00da91e`. Divide-by-384 frame and clock slots; `consensus`.
//! 5. **P5** — RF5C164 appendix §§4-3, 4-9; GPGX `pcm.c:135-176` and ares `pcm.cpp:18-40` at `1875ec6ec4`. Marker re-read `official`; sign polarity `consensus` of GPGX/ares/BlastEm/jgenesis/MiSTer/MAME (PicoDrive inverts).
//! 6. **P6** — RF5C164 appendix §4-7 p. 12; mcd-verificator `pcm.c:154-157,309-318` at `20c883bc`. Integer readback and five-cycle guidance; `official`.
//! 7. **P7** — Sega technical bulletin #2 (correction of appendix p. 11), translated PCM notes pp. 7-8; appendix §§4-5-4-7, 7; hardware manual p. 62. Access/spacing rules; `official`. Bulletin #2 supersedes the 16/384/48 appendix row.
//! 8. **P8** — GPGX `pcm.c:51-70`; ares `pcm.cpp:122-126` at `1875ec6ec4`; MiSTer `PCM.vhd:112-124,218-225` at `a3a3da81`. Shared reset fields `consensus`; differing PAN/mask/RAM retention `unknown`.
//! 9. **P9** — RF5C164 appendix §§1, 3, 4-3, 4-8; jgenesis `rf5c164.rs:172-200` and MiSTer `PCM.vhd:245-269` (magnitude shift); GPGX `pcm.c:162-185` (signed shift). Multiply/pan/limit labels `official`; `>>5` and signed saturation are comparison profiles.
//! 10. **P10** — BlastEm `rf5c164.c:56-91,118-148,178-185,232-239`; GPGX `pcm.c:399-427`. Pending-write model and bank-vs-DMA order `single-source` each; initial DMA cursor is the CD-drive destination-4 contract.
//! 11. **P11** — GPGX `scd.c:526-537,645-652`, `pcm.c:358-396`; ares `bus-internal.cpp`, `pcm.cpp:48-62`; jgenesis `rf5c164.rs:227-246,275-304`. CPU bus visibility divergences; `single-source` each.
//! 12. **P12** — open digital edges, U-0022; `unknown`.
//! 13. **P13** — Sega Mega-CD Maintenance Manual Export Rev A, §2 block diagram and sub-board schematic (Model 1 signal path via LC7881); `official`.
//! 14. **P14** — [Sega CD II / Mega CD II Service Manual 002 and supplements](https://consolemods.org/wiki/images/2/27/Model_2_Sega_CD_Service_Manual_and_Supplements.pdf), specifications/schematic/parts (Model 2: IC202 LC78815M PCM, IC201 LC7883KM CD-DA); `official`.
//! 15. **P15** — [jgenesis changelog](https://github.com/jsgroth/jgenesis/blob/c00da91eaf406d7bef8775a498646b2e2db51d6c/CHANGELOG.md) (7.97 kHz PCM low-pass option); MAME `megacd.cpp:304-307` at `812ca344`; GPGX `pcm.c:187-189`, `libretro.c:1041-1042` (100% mix defaults). `single-source` each.
//! 16. **P16** — P13-P15 and [MDFourier](https://junkerhq.net/MDFourier/) recording index: no calibrated per-board gain/filter table located; `unknown`.
//! 17. CLEAN-ROOM reference rule (`docs/process/CLEAN-ROOM.md`): GPGX `core/cd_hw/{pcm.c,scd.c}` at `2499cd3e` is the contract; ares at archived `f14ca405` and BlastEm at `1935a966` are the comparison set for the C1-C8 choices. ADR-0005 §4 (canonical 48 kHz audio) and ADR-0002 §3.2 (same-time sampling) govern C1/C7.
use super::Unknown;
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, pod_struct};

pub const CONTRACT_VERSION: &str = "pcm-g-v1";
pub(super) const FRAME_EDGES: u64 = 1536;
const ADDRESS_MASK: u32 = (1 << 27) - 1;

#[derive(Clone, Copy)]
struct Channel {
    env: u8,
    pan: u8,
    fd: u16,
    ls: u16,
    st: u8,
    addr: u32,
}
pod_struct!(Channel {1=>env:u8,2=>pan:u8,3=>fd:u16,4=>ls:u16,5=>st:u8,6=>addr:u32});
impl Channel {
    const POWER: Self = Self {
        env: 0,
        pan: 255,
        fd: 0,
        ls: 0,
        st: 0,
        addr: 0,
    };
}

#[derive(Clone, Copy)]
pub(super) struct Pcm {
    channels: [Channel; 8],
    on: bool,
    pub bank: u8,
    selected: u8,
    off: u8,
    pub held: [i16; 2],
    pub next: u64,
    last_wave: Option<u64>,
    last_register: Option<u64>,
}
pod_struct!(Pcm {1=>channels:[Channel;8],2=>on:bool,3=>bank:u8,4=>selected:u8,5=>off:u8,6=>held:[i16;2],7=>next:u64,8=>last_wave:Option<u64>,9=>last_register:Option<u64>});
impl Pcm {
    pub const POWER: Self = Self {
        channels: [Channel::POWER; 8],
        on: false,
        bank: 0,
        selected: 0,
        off: 255,
        held: [0; 2],
        next: 0,
        last_wave: None,
        last_register: None,
    };

    pub fn quiescent(&self) -> bool {
        !self.on && self.held == [0; 2]
    }

    /// Returns channel fetch count for the cost report (includes loop re-reads).
    pub fn frame(&mut self, wave: &MemBlock) -> u8 {
        let mut sum = [0i32; 2];
        let mut fetches = 0;
        if self.on {
            for (n, c) in self.channels.iter_mut().enumerate() {
                if self.off & (1 << n) != 0 {
                    continue;
                }
                let mut b = wave.bytes()[usize::try_from(c.addr >> 11).unwrap()];
                fetches += 1;
                if b == 255 {
                    c.addr = u32::from(c.ls) << 11;
                    b = wave.bytes()[usize::from(c.ls)];
                    fetches += 1;
                } else {
                    c.addr = (c.addr + u32::from(c.fd)) & ADDRESS_MASK;
                }
                if b == 255 {
                    continue;
                }
                let magnitude = i32::from(b & 127);
                let value = if b & 128 != 0 { magnitude } else { -magnitude };
                sum[0] += (value * i32::from(c.env) * i32::from(c.pan & 15)) >> 5;
                sum[1] += (value * i32::from(c.env) * i32::from(c.pan >> 4)) >> 5;
            }
        }
        self.held =
            sum.map(|v| i16::try_from(v.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap());
        self.next += FRAME_EDGES;
        fetches
    }

    pub fn reset(&mut self, wave: &mut MemBlock) {
        // RES0 resets fields and RAM, but the frame grid remains power-on anchored.
        let next = self.next;
        *self = Self {
            next,
            ..Self::POWER
        };
        assert!(wave.fill(0, 65536, 0));
    }

    pub fn access(
        &mut self,
        req: &CycleReq,
        edge: u64,
        strict: bool,
        open: u16,
        wave: &mut MemBlock,
    ) -> Result<u16, Unknown> {
        let a = usize::try_from((req.addr >> 1) & 0x1fff).unwrap();
        let write = req.kind.is_write();
        let lower = req.strobes().1;
        if strict && !write && (req.size != Size::Byte || !lower) {
            return Err(Unknown::PcmWave);
        }
        if !lower {
            return Ok(if write { 0 } else { open });
        }
        if strict {
            let too_close = |last: Option<u64>, clocks: u64| {
                last.is_some_and(|last| edge.saturating_sub(last) < clocks * 4)
            };
            if a >= 0x1000 && (!write || !self.on || too_close(self.last_wave, 18))
                || write && a <= 8 && too_close(self.last_register, if self.on { 385 } else { 49 })
            {
                return Err(Unknown::PcmWave);
            }
        }
        if write {
            let b = req.data.to_le_bytes()[0];
            if a >= 0x1000 {
                assert!(wave.set(usize::from(self.bank) * 4096 + (a & 4095), b));
                self.last_wave = Some(edge);
            } else {
                let c = &mut self.channels[usize::from(self.selected)];
                match a {
                    0 => c.env = b,
                    1 => c.pan = b,
                    2 => c.fd = (c.fd & 0xff00) | u16::from(b),
                    3 => c.fd = (c.fd & 0x00ff) | (u16::from(b) << 8),
                    4 => c.ls = (c.ls & 0xff00) | u16::from(b),
                    5 => c.ls = (c.ls & 0x00ff) | (u16::from(b) << 8),
                    6 => {
                        c.st = b;
                        if self.off & (1 << self.selected) != 0 {
                            c.addr = u32::from(b) << 19;
                        }
                    }
                    7 => {
                        self.on = b & 128 != 0;
                        if b & 64 != 0 {
                            self.selected = b & 7;
                        } else {
                            self.bank = b & 15;
                        }
                    }
                    8 => {
                        self.off = b;
                        for (n, c) in self.channels.iter_mut().enumerate() {
                            if b & (1 << n) != 0 {
                                c.addr = u32::from(c.st) << 19;
                            }
                        }
                    }
                    _ => {}
                }
                if a <= 8 {
                    self.last_register = Some(edge);
                }
            }
            Ok(0)
        } else {
            Ok(u16::from(match a {
                0x10..=0x1f => {
                    (self.channels[(a - 0x10) / 2].addr >> (11 + (a & 1) * 8)).to_le_bytes()[0]
                }
                0x1000..=0x1fff => wave.bytes()[usize::from(self.bank) * 4096 + (a & 4095)],
                _ => 255,
            }))
        }
    }

    pub fn valid(&self, cut_edge: u64) -> bool {
        self.bank < 16
            && self.selected < 8
            && self.channels.iter().all(|c| c.addr <= ADDRESS_MASK)
            && self.next % FRAME_EDGES == 0
            && Some(self.next) == cut_edge.checked_next_multiple_of(FRAME_EDGES)
            && self.last_wave.is_none_or(|e| e < cut_edge)
            && self.last_register.is_none_or(|e| e < cut_edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::CycleKind;
    use top_state::{MemClass, MemId};
    fn ram() -> MemBlock {
        MemBlock::new(
            MemId {
                path: *b"test",
                key: 1,
            },
            MemClass::Volatile,
            65536,
        )
    }
    fn req(a: u32, b: u8, write: bool) -> CycleReq {
        CycleReq {
            addr: 0xff_0001 + 2 * a,
            data: u32::from(b),
            size: Size::Byte,
            kind: if write {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            ..CycleReq::default()
        }
    }
    fn write(p: &mut Pcm, w: &mut MemBlock, a: u32, b: u8) {
        p.access(&req(a, b, true), 0, false, 0, w).unwrap();
    }
    fn addr(p: &mut Pcm, w: &mut MemBlock, n: u32) -> u16 {
        p.access(&req(0x10 + 2 * n, 0, false), 0, false, 0, w)
            .unwrap()
            | (p.access(&req(0x11 + 2 * n, 0, false), 0, false, 0, w)
                .unwrap()
                << 8)
    }

    /// R1: `crates/top-core/src/mcd/pcm.rs` C2 signed-shift and clamp profile (consensus, U-0231).
    #[test]
    fn r1_all_channels_follow_the_hand_checked_signed_vectors() {
        for n in 0..8 {
            for (b, env, pan, expected) in [
                (0x81, 31, 1, [0, 0]),
                (1, 31, 1, [-1, 0]),
                (0xfe, 255, 0xf0, [0, 15060]),
                (0x7e, 255, 15, [-15061, 0]),
                (0x80, 255, 255, [0, 0]),
                (0, 255, 255, [0, 0]),
            ] {
                let mut p = Pcm::POWER;
                let mut w = ram();
                write(&mut p, &mut w, 7, 0xc0 | n);
                write(&mut p, &mut w, 0, env);
                write(&mut p, &mut w, 1, pan);
                write(&mut p, &mut w, 8, 255 ^ (1 << n));
                assert!(w.set(0, b));
                assert_eq!(p.frame(&w), 1);
                assert_eq!(p.held, expected, "channel {n}, byte {b}");
            }
        }
        for (b, expected) in [(0xfe, i16::MAX), (0x7e, i16::MIN)] {
            let mut p = Pcm::POWER;
            let mut w = ram();
            assert!(w.set(0, b));
            for n in 0..8 {
                write(&mut p, &mut w, 7, 0xc0 | n);
                write(&mut p, &mut w, 0, 255);
            }
            write(&mut p, &mut w, 8, 0);
            assert_eq!(p.frame(&w), 8);
            assert_eq!(p.held, [expected; 2]);
        }
    }

    /// R2: fetched markers reload without stepping; intervening markers skip.
    #[test]
    fn r2_loop_and_skipped_marker_address_tables() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        write(&mut p, &mut w, 7, 0xc0);
        write(&mut p, &mut w, 0, 255);
        write(&mut p, &mut w, 3, 0x10);
        write(&mut p, &mut w, 4, 4);
        write(&mut p, &mut w, 8, 254);
        assert!(w.write(0, &[0x81, 255, 0x82, 255, 0x83, 0x84, 255, 255]));
        for (address, held) in [(2, 119), (4, 239), (6, 358), (4, 358), (6, 358), (4, 358)] {
            p.frame(&w);
            assert_eq!(addr(&mut p, &mut w, 0), address);
            assert_eq!(p.held, [held; 2]);
        }
        // Marker at ST, a run of markers, and LS itself a marker.
        for (start, ls, expected_address, expected_level) in
            [(0, 4, 4, 358), (0, 6, 6, 0), (0, 7, 7, 0)]
        {
            assert!(w.set(start, 255));
            write(&mut p, &mut w, 8, 255);
            write(&mut p, &mut w, 4, ls);
            write(&mut p, &mut w, 8, 254);
            for i in 0..3 {
                p.frame(&w);
                assert_eq!(
                    addr(&mut p, &mut w, 0),
                    if ls == 4 && i == 1 {
                        6
                    } else {
                        expected_address
                    }
                );
                assert_eq!(p.held, [expected_level; 2]);
            }
        }
        p.channels[0].addr = ADDRESS_MASK;
        p.channels[0].fd = 1;
        assert!(w.set(65535, 0x81));
        p.frame(&w);
        assert_eq!(p.channels[0].addr, 0);
    }

    #[test]
    fn r3_st_and_repeated_choff_rebase_only_stopped_channels() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        write(&mut p, &mut w, 7, 0xc0);
        write(&mut p, &mut w, 6, 1);
        assert_eq!(addr(&mut p, &mut w, 0), 256);
        write(&mut p, &mut w, 8, 254);
        write(&mut p, &mut w, 6, 2);
        assert_eq!(addr(&mut p, &mut w, 0), 256);
        write(&mut p, &mut w, 8, 255);
        assert_eq!(addr(&mut p, &mut w, 0), 512);
        // Readback must not latch or suppress a subsequent CHOFF rewrite.
        p.channels[0].addr = 7 << 11;
        assert_eq!(addr(&mut p, &mut w, 0), 7);
        write(&mut p, &mut w, 8, 255);
        assert_eq!(addr(&mut p, &mut w, 0), 512);
    }

    #[test]
    fn r4_global_suspend_freezes_then_resumes() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        assert!(w.fill(0, 65536, 0x81));
        write(&mut p, &mut w, 7, 0xc0);
        write(&mut p, &mut w, 0, 255);
        write(&mut p, &mut w, 3, 8);
        write(&mut p, &mut w, 8, 254);
        p.frame(&w);
        assert_eq!(addr(&mut p, &mut w, 0), 1);
        assert_eq!(p.held, [119; 2]);
        write(&mut p, &mut w, 7, 0x40);
        assert_eq!(p.held, [119; 2]);
        for _ in 0..3 {
            assert_eq!(p.frame(&w), 0);
            assert_eq!(p.held, [0; 2]);
            assert_eq!(addr(&mut p, &mut w, 0), 1);
        }
        write(&mut p, &mut w, 7, 0xc0);
        p.frame(&w);
        assert_eq!(addr(&mut p, &mut w, 0), 2);
        assert_eq!(p.held, [119; 2]);
    }

    /// PAN=$FF and RES0 wave clearing are single-source (G), `crates/top-core/src/mcd/pcm.rs` C4.
    #[test]
    fn r6_power_and_peripheral_reset_fields_and_wave() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        assert_eq!(p.off, 255);
        assert!(!p.on);
        assert!(p.channels.iter().all(|c| c.pan == 255
            && c.addr == 0
            && c.env == 0
            && c.fd == 0
            && c.st == 0
            && c.ls == 0));
        write(&mut p, &mut w, 7, 0xc7);
        write(&mut p, &mut w, 6, 255);
        write(&mut p, &mut w, 0, 255);
        assert!(w.fill(0, 65536, 0xfe));
        p.frame(&w);
        p.reset(&mut w);
        assert_eq!(p.next, 1536);
        assert_eq!(p.bank, 0);
        assert_eq!(p.selected, 0);
        assert_eq!(p.off, 255);
        assert_eq!(p.held, [0; 2]);
        assert!(w.bytes().iter().all(|b| *b == 0));
        assert!(p.channels.iter().all(|c| c.pan == 255 && c.addr == 0));
    }

    #[test]
    fn r8_bulletin_spacing_boundaries_stop_before_mutation() {
        let mut w = ram();
        let mut p = Pcm::POWER;
        assert_eq!(
            p.access(&req(0x1000, 1, false), 0, true, 0, &mut w),
            Err(Unknown::PcmWave)
        );
        assert_eq!(
            p.access(&req(0x1000, 1, true), 0, true, 0, &mut w),
            Err(Unknown::PcmWave)
        );
        assert_eq!(w.bytes()[0], 0);
        p.access(&req(0, 3, true), 0, true, 0, &mut w).unwrap();
        assert_eq!(
            p.access(&req(0, 4, true), 195, true, 0, &mut w),
            Err(Unknown::PcmWave)
        );
        assert_eq!(p.channels[0].env, 3);
        p.access(&req(7, 128, true), 196, true, 0, &mut w).unwrap();
        assert_eq!(
            p.access(&req(0, 5, true), 196 + 1539, true, 0, &mut w),
            Err(Unknown::PcmWave)
        );
        p.access(&req(0, 5, true), 196 + 1540, true, 0, &mut w)
            .unwrap();
        p.access(&req(0x1000, 7, true), 2000, true, 0, &mut w)
            .unwrap();
        assert_eq!(
            p.access(&req(0x1000, 8, true), 2071, true, 0, &mut w),
            Err(Unknown::PcmWave)
        );
        assert_eq!(w.bytes()[0], 7);
        p.access(&req(0x1000, 8, true), 2072, true, 0, &mut w)
            .unwrap();
        assert_eq!(w.bytes()[0], 8);
        let mut even = req(0, 0, false);
        even.addr -= 1;
        assert_eq!(
            p.access(&even, 2100, true, 0x1234, &mut w),
            Err(Unknown::PcmWave)
        );
        let word = CycleReq {
            size: Size::Word,
            ..even
        };
        assert_eq!(
            p.access(&word, 2100, true, 0, &mut w),
            Err(Unknown::PcmWave)
        );
        // Playable profile applies all accesses immediately, independent of history.
        p.access(&req(0x1000, 9, false), 2100, false, 0, &mut w)
            .unwrap();
        p.access(&req(7, 0, true), 2100, false, 0, &mut w).unwrap();
        p.access(&req(0x1000, 9, true), 2100, false, 0, &mut w)
            .unwrap();
        assert_eq!(w.bytes()[0], 9);
    }

    #[test]
    fn state_validation_checks_all_channel_and_phase_bounds() {
        let power = Pcm::POWER;
        assert!(power.valid(0));
        let mut bad = power;
        bad.bank = 16;
        assert!(!bad.valid(0));
        bad = power;
        bad.selected = 8;
        assert!(!bad.valid(0));
        bad = power;
        bad.channels[7].addr = 1 << 27;
        assert!(!bad.valid(0));
        bad = power;
        bad.next = 1;
        assert!(!bad.valid(0));
        assert!(!power.valid(1));
        assert!(!power.valid(u64::MAX));
    }

    /// Undriven-lane read values use the single-source (G) profile, `crates/top-core/src/mcd/pcm.rs` C5.
    #[test]
    fn r7_chip_reads_lanes_and_mirror() {
        let mut p = Pcm::POWER;
        let mut w = ram();
        for a in 0..0x1000 {
            if (0x10..0x20).contains(&a) {
                continue;
            }
            assert_eq!(p.access(&req(a, 0, false), 0, false, 0, &mut w), Ok(255));
        }
        let mut even = req(0x1000, 0x55, true);
        even.addr -= 1;
        p.access(&even, 0, false, 0, &mut w).unwrap();
        assert_eq!(w.bytes()[0], 0);
        even.kind = CycleKind::Read;
        assert_eq!(p.access(&even, 0, false, 0xabcd, &mut w), Ok(0xabcd));
        let word = CycleReq {
            size: Size::Word,
            data: 0xab34,
            kind: CycleKind::Write,
            ..even
        };
        p.access(&word, 0, false, 0, &mut w).unwrap();
        assert_eq!(w.bytes()[0], 0x34);
        let mirror = CycleReq {
            addr: word.addr + 0x4000,
            kind: CycleKind::Read,
            ..word
        };
        assert_eq!(p.access(&mirror, 0, false, 0xffff, &mut w), Ok(0x34));
        // Consecutive word beats of a longword reach two successive chip bytes.
        p.access(
            &CycleReq {
                addr: word.addr + 2,
                data: 0xcd56,
                ..word
            },
            0,
            false,
            0,
            &mut w,
        )
        .unwrap();
        assert_eq!(&w.bytes()[..2], &[0x34, 0x56]);
    }
}
