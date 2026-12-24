// SPDX-License-Identifier: MPL-2.0
//! AY-3-8910, AY-3-8914, YM2149F and Sunsoft 5B programmable sound generators.
//!
//! # Used in
//!
//! General Instrument AY-3-8910 and Yamaha YM2149F are discrete PSGs. The
//! Sunsoft 5B integrates a YM-style PSG in a Famicom mapper. The FME-7 and
//! Sunsoft 5A boards share the mapper controls and lack the 5B audio path
//! (official / single-source hardware documentation \[1]\[2]\[3]).
//!
//! # Overview
//!
//! Three tone dividers feed separate channel gates. All three channels can use
//! the shared noise LFSR and envelope. Each channel has a fixed-volume or an
//! envelope-controlled logarithmic DAC. Board routing and gain apply after the
//! chip emits its digital channel levels (official / project contract
//! \[1]\[2]\[3]\[6]).
//!
//! # Register / port map
//!
//! PSG register numbers are hexadecimal. Widths and pin behavior follow
//! \[1]\[2]\[3]. On standalone chips the address latch is written through
//! the control pins, and the selected register is read or written on the
//! data bus. Valid address selection requires the strapped address pattern.
//!
//! ```text
//! reg      field
//! 00/01    A tone period low 8 / high 4
//! 02/03    B tone period low 8 / high 4
//! 04/05    C tone period low 8 / high 4
//! 06       noise period bits 4:0
//! 07       tone disable 2:0, noise disable 5:3, GPIO directions 7:6
//! 08..0A   envelope use bit 4, fixed level bits 3:0 for A/B/C
//! 0B/0C    envelope period low / high byte
//! 0D       shape bits 3:0 = Continue, Attack, Alternate, Hold
//! 0E/0F    GPIO A/B data on AY-3-8910/YM2149F, absent on 5B
//! ```
//!
//! 5B CPU writes in `$C000–$DFFF` latch the selector. Writes in
//! `$E000–$FFFF` send data to the selected register when the selector's
//! upper nibble is zero. Selectors `$0E/$0F` and R7 GPIO direction bits have
//! no external effect. The PSG ports do not drive CPU reads (single-source
//! hardware documentation \[3], comparison \[4]\[5]).
//!
//! # Behaviour and quirks
//!
//! 1. **Clock domains** (official / single-source hardware documentation
//!    \[1]\[2]\[3]). AY uses the external clock directly. YM2149F uses it
//!    directly with `/SEL` high (including an open pin pulled high) and
//!    divides it by two with `/SEL` low. The integrated 5B permanently
//!    divides CPU M2 by two. With `F` the clock after this selection and
//!    `P` the corresponding period, the intervals are:
//!
//!    | Event | AY-3-8910 | YM2149F | Sunsoft 5B in M2 cycles |
//!    |---|---|---|---|
//!    | Tone output toggles | `8P` | `8P` | `16P` |
//!    | Noise LFSR advances | `16P` | `16P` | `32P` |
//!    | Envelope advances one code | `16P` | `8P` | `16P` |
//!
//!    The tone frequency is half the toggle rate. A full single ramp is
//!    16 AY steps or 32 YM/5B steps. A repeating triangle takes two ramps.
//! 2. **Counters and gates** (single-source hardware documentation \[3],
//!    official register fields \[1]\[2], project contract for shared
//!    starting policy). Count elapsed prescaled ticks. On reaching the
//!    period, clear the elapsed counter and advance that generator. Use
//!    period 1 for 5B period 0, and for standalone tone/noise period 0.
//!    For standalone envelope period 0 use half the period-1 interval
//!    provisionally (U-1150). Shortening the period can cause an advance
//!    on the next qualifying clock. The square wave flips at each tone
//!    event. Noise uses a 17-bit LFSR, equivalently a right shift with
//!    feedback bit 0 XOR bit 3 into bit 16 and bit 0 as the output.
//!    The channel gate is `(tone OR tone_disabled) AND
//!    (noise OR noise_disabled)`. A closed gate selects DAC zero. Muting
//!    gates or setting a DAC level to zero leaves all generators running.
//! 3. **Envelope shape** (official / single-source hardware documentation
//!    \[1]\[2]\[3]). Each R13 write resets elapsed envelope time, ends any
//!    hold and starts at the appropriate endpoint. Attack 0 starts high and
//!    descends. Attack 1 starts low and ascends. Continue 0 runs one ramp
//!    then holds zero. Continue 1 with Hold 0 repeats, reversing direction
//!    on Alternate 1 and repeating the turning endpoint at each reversal.
//!    Continue 1 with Hold 1 holds the ending endpoint for Alternate 0 and
//!    the opposite endpoint for Alternate 1.
//! 4. **DAC tables** (project contract, nominal logarithmic curves informed
//!    by \[1]\[2]\[3], U-1150). The provisional normalized integer scale
//!    uses 32767 for the peak, about 3 dB per AY level and 1.5 dB per YM/5B
//!    envelope level. These are nominal curves. Board loading and low-level
//!    behavior need measurements. Index from minimum to maximum:
//!
//!    ```text
//!    AY (16 levels), fixed volume or envelope:
//!    0, 260, 368, 519, 734, 1036, 1464, 2067,
//!    2920, 4125, 5827, 8231, 11626, 16422, 23197, 32767
//!
//!    YM/5B (32 levels), envelope:
//!    0, 0, 219, 260, 309, 368, 437, 519,
//!    617, 734, 872, 1036, 1232, 1464, 1740, 2067,
//!    2457, 2920, 3471, 4125, 4903, 5827, 6925, 8231,
//!    9782, 11626, 13818, 16422, 19518, 23197, 27570, 32767
//!    ```
//!
//!    A nonzero YM/5B fixed nibble `n` selects code `2n+1`. Fixed zero
//!    selects zero. The measured 5B low envelope pair both produce silence
//!    \[3]. Emit the three gate-scaled integer levels separately. A board
//!    can sum those levels in a wide integer before applying gain.
//! 5. **Reset** (official for standalone registers \[1]\[2], project
//!    contract for deterministic phases, U-1150/U-1151). Clear standalone
//!    register latches on asserted chip reset. For deterministic cold boot
//!    also zero the selected register, prescaler phase, elapsed counters,
//!    tone bits and held outputs, seed noise with nonzero word 1, and hold
//!    the envelope at zero until a shape write. Use those same digital
//!    defaults for the 5B cold boot. Preserve 5B state across console soft
//!    reset absent a cartridge-local reset event. Fixed volume starts at
//!    zero, so starting oscillator and envelope phase are initially hidden.
//! 6. **Reference coverage and state** (comparison / project contract
//!    \[3]\[4]\[5]\[6]). Mesen2 only supplies a tone/fixed-volume 5B
//!    comparison. ares forwards the ports to its YM model and clocks it
//!    once per 16 M2 cycles. The complete Stage 2 PSG for `#784` (I-AY1)
//!    and 5B integration for `#792` (I-NES-EXP-5B) retain chip/clock
//!    variant, selected address (including invalid selection), register
//!    latches, prescaler residues, elapsed counters, tone bits, LFSR,
//!    envelope position/direction/hold, and held channel values.
//!    `NEXP` v1 owns the 5B snapshot and ADR-0029 binds board and mixer
//!    identity. At restore, validate widths, selectors, phases and variant
//!    before mutation. A compatibility change to state or output uses the
//!    append-only schema/version or behaviour-epoch rules. Use caller-fed
//!    clocks and integer output throughout.
//! 7. **AY-3-8914** (single-source and consensus marks in
//!    `docs/research/intv/hardware.md` §4). The part used by the Mattel
//!    Intellivision has the AY-3-8910 generators behind another address
//!    order; the board maps addresses to the register numbers used here.
//!    Its level registers have six bits: bits 5:4 = 0 select the fixed
//!    level, 3 the envelope, 2 and 1 the envelope code shifted right by one
//!    and two places (provisional, U-4303). A tone period of zero counts
//!    4096. Bytes read back as written.
//! 8. **Port reads** (official \[1]). R7 bits 6 and 7 make port A and port
//!    B outputs when set. An input port reads its pins, which the board
//!    passes to the read call; the chip keeps no pin state.
//!
//! # Known unknowns
//!
//! - [U-4303](../../../docs/unknowns/U-4303-intv-ay-3-8914-level-envelope-and-dac.md) — AY-3-8914 level settings, read-back and DAC curve.
//! - [U-1150](../../../docs/unknowns/U-1150-nes-ay-low-level-dac-and-phase.md) — loaded DAC curves, reset phase and zero-period cases.
//! - [U-1151](../../../docs/unknowns/U-1151-nes-5b-decode-and-reset.md) — 5B reset and legacy board detection.
//!
//! # References
//!
//! - \[1] General Instrument, *AY-3-8910/8912 Programmable Sound Generator Data Manual*, register, envelope and pin sections. <https://www.manuallib.com/download/2023-10-31/AY-3-8910%208912%20PROGRAMMABLE%20SOUND%20GENERATOR%20DATA%20MANUAL.pdf>
//! - \[2] Yamaha, *YM2149 Software-Controlled Sound Generator*, pin description and tone/noise/envelope register tables. <https://dtech.lv/files_ym/ym2149.pdf>
//! - \[3] `NESdev`, *Sunsoft 5B audio* and *Sunsoft FME-7*, including hardware experiment links. <https://www.nesdev.org/wiki/Sunsoft_5B_audio> and <https://www.nesdev.org/wiki/Sunsoft_FME-7>
//! - \[4] `SourMesen`, Mesen2 at `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/Mappers/Audio/Sunsoft5bAudio.h:19-74` and `Core/NES/Mappers/Audio/Sunsoft5bAudio.h:87-132`. <https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2>
//! - \[5] ares contributors, ares at `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/cartridge/board/sunsoft-5b.cpp:35-49`, `ares/fc/cartridge/board/sunsoft-5b.cpp:111-117` and `ares/fc/cartridge/board/sunsoft-5b.cpp:147-165`. <https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558>
//! - \[6] `TopEmu`, ADR-0029 `docs/adr/0029-nes-family.md:303-304`, `docs/adr/0029-nes-family.md:321-329`, `docs/adr/0029-nes-family.md:347-350` and [AGENTS.md](../../../AGENTS.md).
//!
//! # Provenance
//!
//! Stage 1 researcher `gpt-6.2-sol`, issue #740, epic #353. Zero vendor-source
//! exposure. Stage 2 implements from this spec and qualified test evidence. Its
//! author may read the reference emulator source but copies nothing from it.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod chip;
mod state;
mod tables;

#[cfg(test)]
mod tests;

pub use chip::{AyChip, AyOutput};
pub use state::{
    AyScalars, AySnapshot, AyVariant, VARIANT_AY38910, VARIANT_AY38914, VARIANT_SUNSOFT_5B,
    VARIANT_YM2149F_SEL_HIGH, VARIANT_YM2149F_SEL_LOW,
};
pub use tables::{AY_DAC_TABLE, YM_DAC_TABLE, channel_dac, reg_mask};
