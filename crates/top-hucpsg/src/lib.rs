// SPDX-License-Identifier: MPL-2.0
//! `HuC6280` PSG — the six-channel wavetable sound generator inside the Hudson
//! `HuC6280` / `HuC6280A`, and the PSG core of the PC-FX `HuC6230`.
//!
//! This module is the specification, the hardware constants and the chip
//! ([`Psg`], issue #536). The implementation was written from this text.
//!
//! # Used in
//!
//! PC Engine, `TurboGrafx-16`, `SuperGrafx` and the CD-ROM² family, inside the
//! CPU package. The PC-FX `HuC6230` is to reuse this crate \[2]\[9]. Which board
//! carries which revision, how the registers are decoded, resampling, DC
//! removal and mixing with other sound sources belong to the board, not here.
//!
//! # Overview
//!
//! Six channels. Each plays a 32-entry, 5-bit waveform, or takes 5-bit values
//! directly from the CPU (DDA). The last two can produce noise instead. The
//! second channel can frequency-modulate the first (LFO). Each channel has a
//! 5-bit volume and a left/right balance, and a global left/right volume
//! applies to the stereo mix (official \[1] PB-1..PB-4).
//!
//! This text numbers channels 0 to 5, as the select register does. The vendor
//! manual calls them ch.1 to ch.6.
//!
//! The PSG clock is the NTSC master clock divided by [`CLOCK_DIVIDER`]:
//! 21,477,270 / 6 = 3,579,545 Hz. One period of that clock is a **tick** below.
//! The manual states a 7.16 MHz supply from the CPU and divides every formula
//! by 2 (official \[1] PB-9). The CPU's `CSL`/`CSH` speed switch does not change
//! it (consensus \[3]\[4]).
//!
//! # Register / port map
//!
//! Write only. Only the low 4 bits of the register offset are decoded
//! ([`REGISTER_MASK`], consensus \[3]\[4]\[7]). Reads are not driven by the PSG;
//! the CPU spec owns the value they return.
//!
//! ```text
//! Offset  Name          Bits                          Scope
//! $0      Select        [2:0] channel (6, 7 = none)   chip
//! $1      Global volume [7:4] left, [3:0] right       chip
//! $2      Frequency low [7:0] = F[7:0]                selected channel
//! $3      Frequency hi  [3:0] = F[11:8]               selected channel
//! $4      Control       7 ON, 6 DDA, [4:0] volume     selected channel
//! $5      Balance       [7:4] left, [3:0] right       selected channel
//! $6      Data          [4:0] wave / DDA value        selected channel
//! $7      Noise         7 NE, [4:0] noise data        selected, 4 or 5 only
//! $8      LFO frequency [7:0]                         chip
//! $9      LFO control   7 TRG, [1:0] CTL              chip
//! $A-$F   none          ignored
//! ```
//!
//! Layout is official \[1] PB-2..PB-6 and matches \[2]. Writes to `$2`–`$7` with
//! select 6 or 7 change nothing (consensus \[3]\[4]\[5]). Writes to `$7` with
//! select 0–3 change nothing (official \[1] PB-2). Unused bits are not stored.
//!
//! # Behaviour and quirks
//!
//! ## State
//!
//! | State | Width | Power-on |
//! |---|---|---|
//! | select | 3 | 0 |
//! | global volume | 8 | 0 |
//! | LFO frequency | 8 | 0 |
//! | LFO control (`TRG`, `CTL`) | stored mask `$83` | 0 |
//! | per channel: frequency `F` | 12 | 0 |
//! | per channel: control (`ON`, `DDA`, volume) | stored mask `$DF` | 0 |
//! | per channel: balance | 8 | 0 |
//! | per channel: wave RAM | 32 × 5 | 0 (U-1623) |
//! | per channel: wave address | 5 | 0 |
//! | per channel: DDA latch | 5 | 0 |
//! | per channel: frequency counter | at least 21 (up to 1,048,576) | 0 |
//! | channels 4, 5: noise control (`NE`, data) | stored mask `$9F` | 0 |
//! | channels 4, 5: noise LFSR | 18 | [`LFSR_SEED`] |
//! | channels 4, 5: noise counter | 11 (1..=1984) | 1 |
//! | channels 4, 5: noise output bit | 1 | 0 |
//!
//! What the reset pin clears is not established (U-1623). The PSG offers only
//! the power-on state above; until a reset path is specified, the board treats
//! a reset as power-on.
//!
//! ## One tick
//!
//! 1. **Order.** Process channels 0 to 5 in ascending order. Channel 0 therefore
//!    reads channel 1's value from **before** channel 1 advances in the same
//!    tick (single-source \[3]).
//! 2. **Noise (channels 4, 5), every tick.** It runs whatever `ON`, `DDA`, `NE`
//!    and the volumes are (hw-measured \[8]). If the noise counter is 1 or less:
//!    reload it with the noise period (note 9), set the output bit to LFSR bit 0,
//!    then shift the LFSR. Otherwise decrement it. With the power-on counter of
//!    1, the first tick shifts.
//! 3. **Waveform counter.** It counts only when `ON` = 1, `DDA` = 0, the channel
//!    is not in noise mode (note 10), and, for channel 1, the LFO is not held
//!    (note 13). Decrement it; when it reaches 0, reload it with the channel
//!    period (notes 4 and 12) and set the wave address to
//!    `(address + 1) & 31`.
//!
//! ## Waveform, DDA and wave RAM
//!
//! 4. **Period.** A wave entry lasts `F` ticks, and `F` = 0 lasts 4096
//!    ([`ZERO_FREQUENCY_PERIOD`]). A full 32-entry cycle is
//!    `3,579,545 / (32 × F)` Hz (official \[1] PB-9). The manual forbids `F` = 0;
//!    the 4096 value is consensus \[3]\[4]\[5]\[6]. The counter is compared by
//!    reaching zero, so the first entry after a reload also lasts a full period.
//! 5. **Frequency writes** (`$2`, `$3`) do not reload the counter. The new value
//!    is used at the next reload (consensus \[3]\[4]\[5]\[6]).
//! 6. **Control write** (`$4`). Store the value. Then:
//!    - if the new `DDA` bit is 1, set the wave address to 0. The address
//!      therefore stays 0 while `DDA` is set, with `ON` 0 or 1, and playback
//!      after clearing `DDA` starts at entry 0 (official \[1] PB-4; \[3] differs
//!      when `ON` = 1, see "Reference divergences");
//!    - if `ON` changes from 0 to 1, reload the frequency counter with the
//!      current channel period. The wave address does not advance
//!      (single-source \[3], U-1617).
//!
//!    Clearing `DDA` while `ON` stays 1 keeps the frequency counter's remaining
//!    value (single-source \[3], U-1617).
//! 7. **Data write** (`$6`), value `v = data & $1F`:
//!    - `DDA` = 1: DDA latch := `v`, with `ON` 0 or 1. Wave RAM and address do
//!      not change (official \[1] PB-5). This lets software preload the level
//!      before setting `ON` (official \[1] PB-5);
//!    - `DDA` = 0, `ON` = 0: `wave[address] := v`, then
//!      `address := (address + 1) & 31` (official \[1] PB-4, PB-5);
//!    - `DDA` = 0, `ON` = 1: `wave[address] := v` and the address does **not**
//!      change, so the output changes at once unless the channel is in noise
//!      mode (consensus \[3]\[4]\[7]).
//!
//!    The DDA latch and wave RAM are separate: a data write with `DDA` = 0 leaves
//!    the latch alone (single-source \[3]).
//! 8. **DDA output** holds the latch until the next write. There is no interrupt
//!    or FIFO; timing is the software's (official \[1] PB-5).
//!
//! ## Noise
//!
//! 9. **Period.** With `n = noise data & $1F` and `NF = 31 − n`, the LFSR steps
//!    every `64 × NF` ticks ([`NOISE_STEP`]), so higher data is higher pitch
//!    (official \[1] PB-9). At `n` = `$1F` (`NF` = 0, undefined in the manual) it
//!    steps every 32 ticks ([`NOISE_ZERO_PERIOD`], consensus \[3]\[4]\[5]\[9],
//!    U-1620). A write to `$7` does not reload the counter; the new period is
//!    used at the next step (consensus \[3]\[4]).
//! 10. **Noise replaces the waveform** while `NE` = 1 (official \[1] PB-6). The
//!     waveform counter and address are frozen then (single-source \[3],
//!     U-1616). `DDA` = 1 takes precedence over noise (consensus \[3]\[9]).
//! 11. **LFSR.** 18 bits, shifting right. The new bit 17 is the XOR of the old
//!     bits 0, 1, 11, 12 and 17 ([`LFSR_TAPS`]). The sample for a step is the old
//!     bit 0: 0 is level 0, 1 is level 31. After reset the state is 1. The
//!     sequence from that state repeats every 131,071 steps. No register write
//!     changes the state; only the noise steps and reset do. The same on both
//!     revisions (hw-measured \[8]).
//!
//! ## LFO
//!
//! 12. **Modulation.** `modulating` is true when `CTL` ≠ 0 and channel 1 is `ON`.
//!     Let `m = s − 16`, a signed value in −16..=15, where `s` is channel 1's
//!     current 5-bit value: its DDA latch if its `DDA` is set, else
//!     `wave[address]` (table official \[1] PB-7; DDA case single-source
//!     \[3]\[4], U-1622). `shift` = [`LFO_SHIFT`]`[CTL]` = 0, 2 or 4 bits for
//!     `CTL` 1, 2, 3 (official \[1] PB-8). Then:
//!
//!     ```text
//!     channel 0 period = (F0 + m × 2^shift) mod 4096        when modulating
//!                        F0                                 otherwise
//!     a result of 0 means 4096
//!     ```
//!
//!     The arithmetic wraps at 12 bits (consensus \[3]\[4]). The value is
//!     computed when channel 0's counter is reloaded (note 3 or note 6), not on
//!     every tick. `m` does not depend on the DAC revision.
//! 13. **LFO rate and channel 1.** When `CTL` ≠ 0 channel 1's period is
//!     `P1 × L` ticks, where `P1` is `F1` (0 means 4096) and `L` is the LFO
//!     frequency register (0 means 256, [`ZERO_LFO_FREQUENCY`]). A full 32-entry
//!     LFO cycle is `3,579,545 / (32 × P1 × L)` Hz (official \[1] PB-9; `L` = 0
//!     consensus \[3]\[4]\[5]\[9]). When `CTL` = 0 the period is `P1`. Channel 1
//!     is **not muted**: it is audible according to its volume (official \[1]
//!     PB-6).
//! 14. **LFO control write** (`$9`). Store `data & $83`. The LFO is **held** while
//!     `TRG` = 1 and `CTL` ≠ 0. After a write:
//!     - if now held: channel 1's wave address := 0 and its counter := its
//!       period. It does not count while held, and channel 0 is modulated by
//!       channel 1's current value as note 12 defines it: entry 0, or the DDA
//!       latch if channel 1's `DDA` is set (official \[1] PB-6, U-1615);
//!     - else if held before this write: channel 1's counter := its period,
//!       using the new `CTL`;
//!     - otherwise nothing is reloaded.
//!
//!     Writes to `$8` do not reload any counter.
//!
//! ## Volume, output and timing
//!
//! 15. **Attenuation**, in units of 1.5 dB, per channel and per side:
//!
//!     ```text
//!     units = (31 − channel volume) + 2 × (15 − balance) + 2 × (15 − global)
//!     A(units) = floor(255 × 10^(−1.5 × units / 20))     for units 0..=29
//!     A(units) = 0                                       for units ≥ 30
//!     ```
//!
//!     `balance` and `global` are that side's nibble. The 1.5 dB and 3 dB steps
//!     and the cut at 45 dB are official \[1] PB-3, PB-4, PB-10. The integer
//!     scale of 255 with truncation is single-source \[3]. [`ATTENUATION`] holds
//!     the table (U-1619).
//! 16. **Channel sample.** `DDA` set: the DDA latch. Else noise mode: the noise
//!     output bit × 31. Else `wave[address]`.
//! 17. **Output.** For each side:
//!
//!     ```text
//!     level = Σ over channels with ON = 1 of (sample − offset) × A(units)
//!     ```
//!
//!     A channel with `ON` = 0 adds 0. `offset` is the revision's DAC offset
//!     (note 18). The sum needs more than 16 bits: 0..=47,430 for the `HuC6280`,
//!     −24,480..=22,950 for the `HuC6280A`. The level is a pure function of the
//!     current state, so it changes at a tick or at a register write. Volume
//!     writes take effect immediately (single-source \[3], U-1621).
//! 18. **Revisions.** The `HuC6280` DAC is unipolar: `offset` =
//!     [`HUC6280_DAC_OFFSET`] = 0, so an enabled channel carries a DC level that
//!     follows its volume, and enabling or fading it is audible. The `HuC6280A`
//!     centres the signal: `offset` = [`HUC6280A_DAC_OFFSET`] = 16
//!     (single-source \[3]; \[4]\[5] use 15.5, U-1618). Registers, timing, LFSR
//!     and LFO are the same (hw-measured for the LFSR \[8]). The revision is a
//!     construction parameter chosen by the board.
//! 19. **Write timing.** Tick `k` falls on master clock `6k`, counted from
//!     power-on. A write at master time `T` applies after every tick with
//!     `6k ≤ T` (single-source \[3]). The remainder carries over; no tick is lost
//!     or repeated around a write.
//!
//! ## `SoundBox` profile
//!
//! 20. [`Profile::SoundBox`] is the PC-FX `HuC6230` wiring. The board clocks it
//!     at master/3, and the `SoundBox` specification (behaviour 1) decides
//!     where it differs from the package: tone, noise and LFO periods count
//!     twice as many ticks; the waveform counter keeps running in noise mode;
//!     `TRG` holds channel 1 at any `CTL`; with `CTL` ≠ 0 channel 0 is
//!     modulated by channel 1's current value even while channel 1 is off, and
//!     while the modulation is live its period is at least
//!     [`SOUND_BOX_MIN_LFO_PERIOD`] ticks; a sample `s` is `2s − 31` half
//!     units. The saved layout is the same; the board's identity carries the
//!     profile (single-source, U-1751).
//!
//! ## Reference divergences
//!
//! The project reference is \[3]. An oracle comparison will differ in these
//! places, where this text follows other evidence:
//!
//! - a `$4` write with `DDA` = 1 and `ON` = 1 does not reset the address in \[3]
//!   (note 6);
//! - \[3] ignores channel 1's hold and reset on `TRG`, and turns modulation off
//!   while `TRG` = 1 (note 14);
//! - \[3] takes `m = s − offset`, so under its `HuC6280` setting modulation is
//!   0..=31 instead of signed (note 12);
//! - \[3] updates a channel's output level only when the PSG next advances
//!   after some writes, so short stale levels can appear there (note 17).
//!
//! # Known unknowns
//!
//! - U-1615: LFO `TRG`: whether modulation continues while held, the counter
//!   phase, and `TRG` with `CTL` = 0.
//! - U-1616: whether the waveform address advances while noise is enabled.
//! - U-1617: wave address and counter phase at channel enable and DDA exit.
//! - U-1618: DAC offsets of both revisions and which consoles carry which.
//! - U-1619: the real attenuation curve, its cut-off and integer scale.
//! - U-1620: noise period at data `$1F` and the noise counter phase.
//! - U-1621: latency of volume changes.
//! - U-1622: the LFO source value while channel 1 is in DDA, and sampling order.
//! - U-1623: power-on contents and the effect of a warm reset.
//!
//! The PC-FX noise generator has not been measured \[8]; the PC-FX sound spec
//! owns that question.
//!
//! # References
//!
//! Provenance: written for issue #477 by a research agent that read the source
//! of \[3]–\[7] and \[9]. That agent may also implement this crate.
//!
//! 1. Hudson Soft, *`HuC6280` CMOS Programmable Sound Generator Manual*, pages
//!    PB-1..PB-12, scan in <https://archive.org/details/PCEDev> (PDF SHA-1
//!    `e40a19fde381cf333e44825332eb6b0fc58d7279`).
//! 2. Paul Clifford, *PC Engine Hardware: PSG*,
//!    <http://www.magicengine.com/mkit/doc_hard_psg.html>. Its LFO shift counts
//!    and "channel 1 muted" disagree with \[1] and are not followed.
//! 3. Mesen2 `20ba206cef5ba207c21203176d02cb9f43dda9fb`:
//!    `Core/PCE/PcePsg.cpp:43-128`, `Core/PCE/PcePsgChannel.cpp:6-181`,
//!    `Core/PCE/PceMemoryManager.cpp:276-280`,
//!    `Core/Shared/SettingTypes.h:536`.
//! 4. Mednafen PCE (beetle-pce-libretro
//!    `974fe085a9842be2069afc95beaf469a90e9ae44`):
//!    `mednafen/hw_sound/pce_psg/pce_psg.cpp:30-65,154-205,394-533,537-753`,
//!    `mednafen/pce/pce.cpp:183-185,348-355`.
//! 5. Geargrafx `9e871983493275a77c56829a33d432d940e18f39`:
//!    `src/huc6280_psg.cpp:168-267,271-411,466-495`,
//!    `src/huc6280_psg_inline.h:44-65`, `src/huc6280_psg.h:902-913`.
//! 6. ares `99a40a48677075c4b6b120ef69c656fe48fbed98`:
//!    `ares/pce/psg/psg.cpp:49-103`, `ares/pce/psg/channel.cpp:6-23`,
//!    `ares/pce/psg/io.cpp:1-80`. It reloads the counter on frequency writes,
//!    uses random noise and has no LFO; not followed.
//! 7. MAME `83e7f7b5b91124bb5ce351468b944e8415277726`:
//!    `src/devices/sound/c6280.cpp:45-171,222-301`.
//! 8. Charles `MacDonald`, "Fun with LFSRs" (2007), recordings from `HuC6280`
//!    and `HuC6280A` machines:
//!    <http://web.archive.org/web/20071129191620/http://cgfm2.emuviews.com:80/blog/index.php?d=25&m=11&y=07&category=4>.
//! 9. `MiSTer` `TurboGrafx16` core `604c8c720826a8114d42942a3836eafb3d6675c9`:
//!    `rtl/HUC6280/psg.vhd:101-178,181-295,305-358`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod chip;

pub use chip::{
    ChannelState, ChannelView, NoiseState, NoiseView, Profile, Psg, PsgConfig, PsgScalars, Revision,
};

/// Shortest carrier period, in ticks, while [`Profile::SoundBox`] modulates.
pub const SOUND_BOX_MIN_LFO_PERIOD: u32 = 7;
/// Master clocks per PSG tick \[1].
pub const CLOCK_DIVIDER: u32 = 6;
/// Number of channels \[1].
pub const CHANNELS: usize = 6;
/// First channel with a noise generator \[1].
pub const FIRST_NOISE_CHANNEL: usize = 4;
/// Decoded register offset bits \[3]\[7].
pub const REGISTER_MASK: u8 = 0x0F;
/// Entries in each waveform \[1].
pub const WAVE_LENGTH: usize = 32;
/// Valid bits of a wave, DDA or noise sample \[1].
pub const SAMPLE_MASK: u8 = 0x1F;
/// Valid bits of the channel frequency \[1].
pub const FREQUENCY_MASK: u16 = 0x0FFF;
/// Ticks per wave entry when the frequency is 0 \[3]\[4].
pub const ZERO_FREQUENCY_PERIOD: u32 = 0x1000;
/// Multiplier used when the LFO frequency register is 0 \[3]\[4].
pub const ZERO_LFO_FREQUENCY: u32 = 0x100;
/// Left shift applied to the LFO value, indexed by `CTL`; index 0 is off \[1].
pub const LFO_SHIFT: [u8; 4] = [0, 0, 2, 4];
/// Value of channel 1 that leaves channel 0 unchanged \[1].
pub const LFO_CENTRE: u8 = 16;
/// Ticks per noise step for each unit of `31 − data` \[1].
pub const NOISE_STEP: u32 = 64;
/// Ticks per noise step when the noise data is `$1F` \[3]\[4].
pub const NOISE_ZERO_PERIOD: u32 = 32;
/// Width of the noise LFSR in bits \[8].
pub const LFSR_BITS: u32 = 18;
/// LFSR bits combined by XOR into the new top bit: 0, 1, 11, 12 and 17 \[8].
pub const LFSR_TAPS: u32 = 0x2_1803;
/// LFSR state after reset \[8].
pub const LFSR_SEED: u32 = 1;
/// Attenuation at and above this many 1.5 dB units is silent \[1].
pub const MUTE_UNITS: u8 = 30;
/// DAC offset of the `HuC6280` \[3].
pub const HUC6280_DAC_OFFSET: u8 = 0;
/// DAC offset of the `HuC6280A` \[3].
pub const HUC6280A_DAC_OFFSET: u8 = 16;
/// `floor(255 × 10^(−1.5 × units / 20))` for `units` 0..=29, then 0 \[1]\[3].
pub const ATTENUATION: [u8; 31] = [
    255, 214, 180, 151, 127, 107, 90, 76, 64, 53, 45, 38, 32, 27, 22, 19, 16, 13, 11, 9, 8, 6, 5,
    4, 4, 3, 2, 2, 2, 1, 0,
];
