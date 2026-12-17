// SPDX-License-Identifier: MPL-2.0
//! Toshiba T6W28 — stereo SN76489-family programmable sound generator.
//!
//! # Used in
//!
//! SNK Neo Geo Pocket (NGP) and Neo Geo Pocket Color (NGPC). MAME uses a
//! common sound configuration for both models (single-source \[4]).
//! The inspected references do not establish sound-chip differences for
//! individual PCB revisions, including the slim Color.
//!
//! # Overview
//!
//! Three square-wave generators and one noise generator each feed two
//! attenuation paths, one per output. SNK documents the four simultaneous
//! voices and the 3.072 MHz Z80-compatible sound CPU (official \[1]).
//! The input clock is 6.144 MHz ÷ 2 = 3.072 MHz, with one counter visit per
//! channel every 16 input clocks (192 kHz, consensus \[2]\[3]\[4]\[5]).
//! See the [NGP board audio spec][board] for the direct DACs and mixer.
//!
//! The shared four-voice topology, 10-bit tone periods, 4-bit attenuation,
//! latch/data byte format and ÷16 counter cadence place the T6W28 in
//! `top-psg` (consensus \[1]\[2]\[3]\[4], compare the [Sega PSG][sega]).
//! The dual-port decoder, stereo attenuators, noise state and counter rules
//! define a distinct variant. In particular, the MD/SMS path's mono ladder,
//! 16-stage noise feedback and period-one timing do not describe this profile.
//! The implementation adds a separate variant type in `top-psg` that reuses
//! only the ÷16 visit cadence and byte-format helpers, if any. The Sega PSG
//! path, its savestate chunk and the MD/SMS goldens stay bit-identical.
//!
//! # Register / port map
//!
//! ```text
//! CPU space    Address    Write (8-bit)                Read
//! Z80 memory   $4000      Right PSG                     $00 in ares
//! Z80 memory   $4001      Left PSG                      $00 in ares
//! TLCS I/O     $0000A0    Right PSG                     See U-1348
//! TLCS I/O     $0000A1    Left PSG                      See U-1348
//! TLCS I/O     $0000A2    Right DAC                     See U-1350
//! TLCS I/O     $0000A3    Left DAC                      See U-1350
//! TLCS I/O     $0000B8    $55 PSG / $AA DAC (ares)       See U-1348
//! TLCS I/O     $0000B9    $55 start/reset / $AA stop Z80 See U-1348
//!
//! Select [6:4]     Left port                     Right port
//! 0, 2            Tone 0/1 period [9:0]         Unused
//! 4               Tone 2 period [9:0]           Noise rate-3 period [9:0]
//! 6               Unused                       Noise mode [2], rate [1:0]
//! 1, 3, 5, 7      Left attenuation [3:0]         Right attenuation [3:0]
//!                 for tones 0/1/2/noise         for tones 0/1/2/noise
//! ```
//!
//! Z80 PSG addresses are on the memory bus (consensus \[2]\[3]\[4]\[5]).
//! Port names identify the attenuation side. The two sides share oscillator
//! output gates (consensus \[2]\[3]\[4]). The matrix shows the ares contract
//! for ambiguous cases.
//!
//! # Behaviour and quirks
//!
//! 1. **Port ownership.** Left writes set the three audible tone periods.
//!    Right writes to selection 4 set a dedicated noise period for rate 3,
//!    independent of audible Tone 2. Right writes to selection 6 choose the
//!    noise rate and mode. Either port sets that side's noise attenuation
//!    through selection 7 (consensus \[2]\[3]\[4] on the audible paths).
//!    MAME and RACE keep full register banks per port. Their output uses the
//!    left bank's tones and right bank's noise, so writes to otherwise unused
//!    slots can change hidden state (\[4]\[5], U-1346).
//! 2. **Shared selection latch (single-source ares \[2]).** A byte with bit 7
//!    set replaces the common selection from bits 6–4, even if the selected
//!    slot is unused on the receiving port. The same byte writes the low four
//!    bits of a period or attenuation, or three bits of right noise control.
//!    A byte with bit 7 clear leaves the selection alone and writes period
//!    bits 9–4 from data bits 5–0 of the *receiving* port. It has no effect
//!    for attenuation, noise control or an unused slot. Mednafen and MAME
//!    use one latch per port and accept continuation bytes for attenuation
//!    and noise control. RACE keeps separate latches and accepts continuations
//!    for period only (\[3]\[4]\[5], U-1346).
//! 3. **Tone timing (single-source ares \[2]).** At a stable period `N`, a
//!    tone toggles every `N + 1` visits. Period zero toggles on every visit.
//!    A period write leaves the live countdown and polarity intact. The next
//!    reload uses the new period. MAME and RACE use `max(1, N)` visits per
//!    toggle. Mednafen uses `N` for the step timing of nonzero periods and
//!    suppresses short-period output, including period zero (\[3]\[4]\[5],
//!    U-1347).
//! 4. **Noise clock (single-source ares \[2]).** Rates 0, 1 and 2 reload the
//!    timer with 16, 32 and 64. Rate 3 reloads with the right port's 10-bit
//!    noise period. The timer changes polarity every reload value plus one
//!    visits and shifts on every low-to-high transition. The fixed rates
//!    therefore shift every 34, 66 or 130 visits. The rate-3 interval is
//!    twice the programmed value plus two visits, including two visits at
//!    zero. Mednafen, MAME and RACE use 32, 64 and 128 visits (512, 1024 and
//!    2048 input clocks), with different rate-3 zero handling (\[3]\[4]\[5],
//!    U-1347).
//! 5. **Noise feedback and reset.** ares shifts a 15-stage register to the
//!    right. Old bit 0 feeds bit 14 in periodic mode. White mode uses old
//!    bits 0 XOR 2. The emitted gate is the inverse of old bit 0, held until
//!    the next shift. A right noise-control latch byte reseeds the register to
//!    `$4000`, even when the value repeats. It leaves the countdown, clock
//!    polarity and held output alone (single-source ares \[2]). Mednafen uses
//!    the same width and write seed, old bits 0 XOR 1 in white mode, and
//!    derives its sign from the current low bit. MAME powers up with
//!    `$4000`, then uses a 16-stage profile with bits 1 XOR 2, reseeds to
//!    `$8000` on control writes and takes the new low bit. RACE's fast path
//!    uses a different feedback polynomial and `$0F35` write seed, and its
//!    band-limited path has yet another feedback model (\[3]\[4]\[5], U-1347).
//! 6. **Attenuation.** Zero is loudest and 15 is silent. The nominal curve
//!    is about 2 dB per step (consensus \[2]\[3]\[4]\[5]). ares uses normalized
//!    amplitude `2^(-index/3)` at indices 0–14 and exact zero at 15. Use that
//!    curve as the reference for a deterministic integer table. MAME and
//!    RACE quantize nominal 2 dB steps and Mednafen's table has a maximum of
//!    64 with coarser quantization. These are model coefficients. The analog
//!    transfer remains U-1349.
//! 7. **Cold start.** The ares chip starts with zero periods, zero counters,
//!    low gates, periodic rate 0, seed `$4000`, selection 0 and all eight
//!    attenuation codes at 15. Its explicit chip reset restores those
//!    defaults. The NGP wrapper's power method resets the source selector
//!    and DAC holds separately and does not invoke that chip reset
//!    (single-source ares \[2], U-1347 and U-1348 for physical reset coupling).
//! 8. **CPU access and gating (single-source ares \[2]).** TLCS and Z80 both
//!    write the same PSG ports and latch. `$B8=$55` selects PSG and advances
//!    its oscillators. `$B8=$AA` selects the two direct DACs and freezes PSG
//!    oscillator time without clearing its state. Both CPUs can still write
//!    the PSG, and TLCS DAC writes still update the holds in PSG mode. The
//!    cold source selection is DAC. `$B9` independently controls whether
//!    the Z80 executes, with reset on `$55` and stop on `$AA` (consensus
//!    \[2]\[3]\[4]). Other values have no action in ares. Mednafen rejects
//!    PSG writes when PSG is disabled, resets the PSG on disable, and
//!    requires the Z80 stopped for TLCS PSG writes. MAME mutes PSG output
//!    and still advances its synthesis, with a TLCS write gate requiring
//!    `$B8=$55` and `$B9=$AA` and both TLCS PSG addresses forwarded to the
//!    same right port. RACE also checks those gate bytes, routes them to
//!    distinct ports, and ties both control addresses to sound-CPU start/stop
//!    (\[3]\[4]\[5], U-1348).
//!    A TLCS word store to $B8 splits into byte writes to $B8 then $B9,
//!    in ascending address order (ares and Mednafen), as for $A2/$A3.
//!
//! # Known unknowns
//!
//! - [U-1346] — Port decode and latch scope on hardware.
//! - [U-1347] — Counter timing, noise polynomial, output edge and reset phase.
//! - [U-1348] — CPU write admission, bus readback and gate/reset coupling.
//! - [U-1349] — PSG attenuation transfer and its dependence on load.
//! - [U-1350] — Direct DAC side, effective bits, hold timing and transfer.
//! - [U-1351] — Connector routing, relative gains and analog response.
//!
//! # Two-port register-trace fixture proposal
//!
//! Start with quiet reset state and PSG selected. Feed byte writes with
//! explicit bus source, address and emulated tick. After each beat, capture
//! the selection, three tone periods, separate noise period, both sets of
//! attenuation codes, noise mode and LFSR. Use debug observations for these
//! assertions. Guest reads exercise bus behavior in a separate trace.
//!
//! - Write L `$C3`, R `$12`, L `$05`. Expect Tone 2 to end at `$053`
//!   and noise pitch at `$120`. Then write R `$A5`, L `$02`. Expect
//!   selection 2 and Tone 1 period `$020`, demonstrating that an unused
//!   right-port slot still changes the common selection.
//! - Write L `$93`, R `$95`, then data-only L `$07`, R `$08`. Expect
//!   Tone 0 attenuation L=3/R=5. Write L `$F1` and R `$F2` and verify
//!   separate noise attenuation on the same gate.
//! - Write R `$E4`, step to a shift with a non-seed LFSR and then issue
//!   L `$E0`, R `$00`. The two writes leave the mode and shifter alone.
//!   Repeat R `$E4` between visits and expect `$4000` with unchanged
//!   timer and held gate. From this seed the white LFSR is `$0004`,
//!   `$4002`, `$2001`, `$5000` after shifts 12–15. In periodic mode
//!   shift 15 returns to `$4000`. Verify fixed-rate spacing, rate 3 with
//!   right pitch zero and nonzero, and a live period write between reloads.
//! - Run through real TLCS/Z80 bus entry points, including a TLCS latch
//!   followed by Z80 data while the Z80 runs, and a write during DAC mode.
//!   Verify phase on return to PSG and test that a `$B9` reset of the CPU
//!   preserves PSG state. Include tone periods 0, 1 and 1023.
//!
//! Mark the shared-latch, gate and exact timing expectations
//! `single-source (ares)`. Repeat the discriminator sequences on hardware
//! before treating them as silicon results.
//!
//! # References
//!
//! 1. SNK, [NEOGEO POCKET System Programming, Sound Control CPU and Main CPU
//!    Memory Map](https://neogeopocket.es/articles/desarrollo-docs/system-programming/),
//!    archived by Neo Geo Pocket España. Toshiba's [TMP95C061 data book,
//!    §3 and internal I/O map](https://bitsavers.trailing-edge.com/components/toshiba/_dataSheet/TMP95c061-ds.pdf)
//!    covers the general MCU. Neither inspected document specifies the
//!    T6W28 serial decoder or the board's direct audio DAC circuitry.
//! 2. ares team, [ares at 99a40a48677075c4b6b120ef69c656fe48fbed98](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98).
//!    `ares/component/audio/t6w28/t6w28.cpp:8–99`, `t6w28.hpp:19–68`,
//!    `serialization.cpp:1–32`, `ares/ngp/psg/psg.cpp:13–84`,
//!    `psg.hpp:22–32`, `ares/ngp/cpu/io.cpp:1–4,634–685,1470–1518`,
//!    `ares/ngp/apu/memory.cpp:1–43`, `apu.cpp:33–81`, and
//!    `ares/ngp/system/system.hpp:43–47`, `system.cpp:100–112`.
//! 3. Mednafen team and Shay Green, [Mednafen at f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ngp).
//!    `src/ngp/T6W28_Apu.cpp:33–80,131–209,261–271,307–372`,
//!    `sound.cpp:30–107`, `mem.cpp:367–414,480–510` and
//!    `Z80_interface.cpp:55–71`.
//! 4. MAME team and Wilbert Pol, [MAME at c94e98df8fa5e863db1cd7eca379200a96936d6a](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a).
//!    `src/devices/sound/t6w28.cpp:7–29,42–98,186–251,257–341` and
//!    `src/mame/snk/ngp.cpp:233–258,285–331,558–562,588–609,852–902`.
//! 5. RACE contributors, [libretro RACE at c660d9ab5aafb47aefff90182ca90d319ad9b077](https://github.com/libretro/RACE/tree/c660d9ab5aafb47aefff90182ca90d319ad9b077).
//!    `race-memory.c:105–148,163–220`, `tlcs900h.c:227–279`,
//!    `neopopsound.c:24–26,51–72,129–199,206–277,363–414`,
//!    `neopopsound.h:49–56` and `neopop_blip.c:75–89,160–188`.
//!    RACE attributes parts of its `NeoPop` sound lineage to older MAME.
//!
//! Research provenance for S-NGP-SOUND (#323). The research author read
//! the cited ares, Mednafen, MAME and RACE sound-chip and board-audio source.
//! The T6W28 and NGP audio implementation belongs to a separate clean-room
//! author working from this spec and its fixtures.
//!
//! [board]: ../../top-audio/src/ngp.rs
//! [sega]: lib.rs
//! [U-1346]: ../../../docs/unknowns/U-1346-t6w28-port-latch.md
//! [U-1347]: ../../../docs/unknowns/U-1347-t6w28-oscillator-timing.md
//! [U-1348]: ../../../docs/unknowns/U-1348-ngp-sound-bus-gates.md
//! [U-1349]: ../../../docs/unknowns/U-1349-t6w28-attenuation-transfer.md
//! [U-1350]: ../../../docs/unknowns/U-1350-ngp-direct-dacs.md
//! [U-1351]: ../../../docs/unknowns/U-1351-ngp-analog-mix.md

// # Implementation notes
//
// This section is the implementer's reading of the spec above. Where the spec
// is silent the choice is listed here and tracked by the unknown named.
//
// - The chip is driven one *visit* at a time (`T6w28::visit`). The board
//   decides when a visit happens, so source gating (quirk 8) lives outside
//   the chip, as in the cited baseline.
// - A tone or the noise timer holds a countdown. A visit with a zero countdown
//   reloads it from the period and flips polarity. Any other visit decrements.
//   That gives a toggle every `N + 1` visits at a stable period (quirk 3),
//   and a period write cannot touch a live countdown. The cold countdown is
//   zero, so every timer flips on its first visit (U-1347, reset phase).
// - The noise timer shifts the register on each low-to-high polarity change
//   (quirk 4). The held noise gate is the inverse of the bit shifted out.
// - Hidden state of the other emulators' per-port banks is not modelled
//   (quirk 1, U-1346). A write to an unused slot only moves the selection.

use top_state::{MemBlock, StateError, Stateful, pod_struct};

/// Attenuation transfer in Q24 (quirk 6): `2^(24 - index/3)` rounded to
/// nearest for codes 0–14 and zero for code 15.
///
/// The values are a deterministic integer table for the ares-style curve.
/// The analog transfer on hardware is U-1349.
pub const LEVELS_Q24: [u32; 16] = [
    16_777_216, 13_316_085, 10_568_984, 8_388_608, 6_658_043, 5_284_492, 4_194_304, 3_329_021,
    2_642_246, 2_097_152, 1_664_511, 1_321_123, 1_048_576, 832_255, 660_561, 0,
];

/// Visits between two shifts of the noise register at the fixed rates 0, 1
/// and 2 are twice `reload + 1`: 34, 66 and 130 (quirk 4).
const FIXED_NOISE_RELOAD: [u16; 3] = [16, 32, 64];
/// Cold and write-time seed of the 15-stage noise register (quirk 5).
const NOISE_SEED: u16 = 0x4000;
/// Number of voices on each output: three tones and the noise generator.
pub const VOICES: usize = 4;

/// Which of the two byte ports receives a write.
///
/// The TLCS-900/H and the Z80 reach the same two ports. Port names identify
/// the attenuation side they control (quirk 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Port {
    /// `$0000A0` for the main CPU, `$4000` for the sound CPU.
    Right,
    /// `$0000A1` for the main CPU, `$4001` for the sound CPU.
    Left,
}

/// Scalar machine state of the T6W28 (ADR-0019, chunk `T6W8`, instance `NPSG`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct T6w28State {
    selection: u8,
    periods: [u16; 3],
    noise_period: u16,
    atten_right: [u8; VOICES],
    atten_left: [u8; VOICES],
    noise_control: u8,
    counters: [u16; 3],
    noise_counter: u16,
    gates: [bool; 3],
    noise_clock: bool,
    noise_gate: bool,
    lfsr: u16,
}

pod_struct!(T6w28State {
    1 => selection: u8 => 0..8, 2 => periods: [u16; 3], 3 => noise_period: u16 => 0..1024,
    4 => atten_right: [u8; VOICES], 5 => atten_left: [u8; VOICES],
    6 => noise_control: u8 => 0..8, 7 => counters: [u16; 3], 8 => noise_counter: u16 => 0..1024,
    9 => gates: [bool; 3], 10 => noise_clock: bool, 11 => noise_gate: bool,
    12 => lfsr: u16 => 0..0x8000,
});

impl T6w28State {
    const COLD: Self = Self {
        selection: 0,
        periods: [0; 3],
        noise_period: 0,
        atten_right: [15; VOICES],
        atten_left: [15; VOICES],
        noise_control: 0,
        counters: [0; 3],
        noise_counter: 0,
        gates: [false; 3],
        noise_clock: false,
        noise_gate: false,
        lfsr: NOISE_SEED,
    };
}

/// The stereo T6W28 sound generator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct T6w28 {
    st: T6w28State,
}

/// Where a byte lands once the receiving port and selection are known.
enum Slot {
    Tone(usize),
    NoisePeriod,
    NoiseControl,
    Attenuation(usize),
    Unused,
}

impl Slot {
    const fn decode(port: Port, selection: u8) -> Self {
        match (port, selection) {
            (Port::Left, 0 | 2 | 4) => Self::Tone(selection as usize / 2),
            (Port::Right, 4) => Self::NoisePeriod,
            (Port::Right, 6) => Self::NoiseControl,
            (_, 1 | 3 | 5 | 7) => Self::Attenuation(selection as usize / 2),
            _ => Self::Unused,
        }
    }
}

impl T6w28 {
    /// Instance path of the chip inside a composition (ADR-0019).
    pub const PATH: [u8; 4] = *b"NPSG";

    /// The cold chip of quirk 7: silent, selection 0, periodic noise rate 0.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            st: T6w28State::COLD,
        }
    }

    /// The chip's own reset restores the cold image (quirk 7).
    pub fn reset(&mut self) {
        *self = Self::power_on();
    }

    /// Advance one visit of every voice (192 kHz on the NGP board).
    ///
    /// Tones and the noise timer share the countdown rule described under
    /// "Implementation notes". The caller owns source gating (quirk 8).
    pub fn visit(&mut self) {
        let st = &mut self.st;
        for voice in 0..3 {
            if st.counters[voice] == 0 {
                st.counters[voice] = st.periods[voice];
                st.gates[voice] = !st.gates[voice];
            } else {
                st.counters[voice] -= 1;
            }
        }
        if st.noise_counter != 0 {
            st.noise_counter -= 1;
            return;
        }
        st.noise_counter = match st.noise_control & 3 {
            rate @ 0..=2 => FIXED_NOISE_RELOAD[usize::from(rate)],
            _ => st.noise_period,
        };
        st.noise_clock = !st.noise_clock;
        if st.noise_clock {
            let old = st.lfsr;
            let feedback = if st.noise_control & 4 != 0 {
                (old ^ (old >> 2)) & 1
            } else {
                old & 1
            };
            st.lfsr = (old >> 1) | (feedback << 14);
            st.noise_gate = old & 1 == 0;
        }
    }

    /// One byte write through either bus (quirks 1, 2 and 8).
    ///
    /// A byte with bit 7 set replaces the common selection and writes the low
    /// nibble. A byte with bit 7 clear leaves the selection alone and writes
    /// the high period bits of the receiving port, when that port owns a
    /// period at the current selection.
    pub fn write(&mut self, port: Port, byte: u8) {
        let st = &mut self.st;
        if byte & 0x80 != 0 {
            st.selection = (byte >> 4) & 7;
            match Slot::decode(port, st.selection) {
                Slot::Tone(voice) => {
                    st.periods[voice] = (st.periods[voice] & 0x3f0) | u16::from(byte & 15);
                }
                Slot::NoisePeriod => {
                    st.noise_period = (st.noise_period & 0x3f0) | u16::from(byte & 15);
                }
                Slot::NoiseControl => {
                    st.noise_control = byte & 7;
                    // Each control latch reseeds, even when the value repeats.
                    st.lfsr = NOISE_SEED;
                }
                Slot::Attenuation(voice) => match port {
                    Port::Right => st.atten_right[voice] = byte & 15,
                    Port::Left => st.atten_left[voice] = byte & 15,
                },
                Slot::Unused => {}
            }
            return;
        }
        let high = u16::from(byte & 0x3f) << 4;
        match Slot::decode(port, st.selection) {
            Slot::Tone(voice) => st.periods[voice] = (st.periods[voice] & 15) | high,
            Slot::NoisePeriod => st.noise_period = (st.noise_period & 15) | high,
            Slot::NoiseControl | Slot::Attenuation(_) | Slot::Unused => {}
        }
    }

    /// Held output gates: tones 0–2, then the noise generator.
    #[must_use]
    pub const fn gates(&self) -> [bool; VOICES] {
        let g = &self.st;
        [g.gates[0], g.gates[1], g.gates[2], g.noise_gate]
    }

    /// Attenuation codes of one side for tones 0–2 and noise.
    #[must_use]
    pub const fn attenuation(&self, port: Port) -> [u8; VOICES] {
        match port {
            Port::Right => self.st.atten_right,
            Port::Left => self.st.atten_left,
        }
    }

    /// Sum of the four gated voice amplitudes of one side in Q24.
    ///
    /// A fully open voice at its high gate contributes `2^24`, so the sum
    /// ranges over `0..=4 * 2^24`. The board divides by four (board audio
    /// quirk 4).
    #[must_use]
    pub fn sum_q24(&self, port: Port) -> u32 {
        let atten = self.attenuation(port);
        self.gates()
            .iter()
            .zip(atten)
            .filter(|(gate, _)| **gate)
            .map(|(_, code)| LEVELS_Q24[usize::from(code)])
            .sum()
    }

    /// The scalar image, for state saving and observation.
    #[must_use]
    pub const fn state(&self) -> &T6w28State {
        &self.st
    }

    /// Common selection, 0–7 (quirk 2).
    #[must_use]
    pub const fn selection(&self) -> u8 {
        self.st.selection
    }

    /// Tone periods for voices 0–2, each at most 1023.
    #[must_use]
    pub const fn tone_periods(&self) -> [u16; 3] {
        self.st.periods
    }

    /// The dedicated rate-3 noise period (quirk 1).
    #[must_use]
    pub const fn noise_period(&self) -> u16 {
        self.st.noise_period
    }

    /// Noise control: bit 2 selects white noise, bits 1–0 the rate.
    #[must_use]
    pub const fn noise_control(&self) -> u8 {
        self.st.noise_control
    }

    /// The 15-stage noise register (quirk 5).
    #[must_use]
    pub const fn lfsr(&self) -> u16 {
        self.st.lfsr
    }

    /// Countdowns of tones 0–2 and the noise timer, for debug observation.
    #[must_use]
    pub const fn countdowns(&self) -> ([u16; 3], u16) {
        (self.st.counters, self.st.noise_counter)
    }

    /// Polarity of the noise timer, which shifts on its rising change.
    #[must_use]
    pub const fn noise_clock(&self) -> bool {
        self.st.noise_clock
    }
}

impl Stateful for T6w28 {
    type Scalars = T6w28State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"T6W8";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut T6w28State) {
        *out = self.st;
    }

    fn load_scalars(&mut self, src: &T6w28State) {
        self.st = *src;
    }

    fn validate(scalars: &T6w28State, (): &()) -> Result<(), StateError> {
        let s = scalars;
        let ok = s.selection < 8
            && s.periods.iter().all(|&p| p < 1024)
            && s.noise_period < 1024
            && s.atten_right.iter().chain(&s.atten_left).all(|&a| a < 16)
            && s.noise_control < 8
            && s.counters.iter().all(|&c| c < 1024)
            && s.noise_counter < 1024
            && s.lfsr < 0x8000;
        if ok {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}
