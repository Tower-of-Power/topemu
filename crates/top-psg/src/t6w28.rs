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
