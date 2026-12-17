// SPDX-License-Identifier: MPL-2.0
//! SNK Neo Geo Pocket and Pocket Color board audio.
//!
//! # Used in
//!
//! Monochrome Neo Geo Pocket and Neo Geo Pocket Color. The cited emulator
//! models use shared audio hardware across the two systems (consensus
//! \[1]\[2]\[3]). Gain calibration by board revision remains U-1351.
//!
//! # Overview
//!
//! The [Toshiba T6W28][psg] supplies left and right PSG signals. Two direct
//! DAC paths take TLCS-900/H writes (consensus for the two byte addresses
//! \[1]\[2]\[3]). The Color has a single internal speaker and stereo
//! headphones (single-source contemporary specification \[5], corroborated
//! by the stock speaker photograph and a published stereo headphone capture
//! \[6]). The monochrome model also has one speaker and a stereo headphone
//! jack (single-source hardware descriptions \[7]). The analog summing
//! network is U-1351.
//!
//! # Register / port map
//!
//! ```text
//! TLCS address  Write width  Destination in the ares baseline
//! $0000A2       8 bits       Right DAC hold
//! $0000A3       8 bits       Left DAC hold
//! $0000B8       8 bits       $55 selects PSG, $AA selects DAC
//! ```
//!
//! Readback of the direct DACs is unqualified. ares provides no DAC latch
//! readback, whereas MAME's I/O shadow returns the byte last stored there
//! (\[1]\[3], U-1350). The Z80 PSG map has no direct DAC entry (consensus
//! \[1]\[2]\[3]\[4]).
//!
//! # Behaviour and quirks
//!
//! 1. **DAC side and width.** The baseline follows ares and MAME for
//!    `$A2=right` and `$A3=left`. Mednafen reverses the side labels and
//!    RACE handles only `$A2` in its mono output path (single-source ares
//!    baseline \[1]\[2]\[3]\[4], U-1350). Each write conveys one complete
//!    byte (consensus \[1]\[2]\[3]). In ares a TLCS word store at `$A2`
//!    dispatches the low byte to right, then the high byte to left on the
//!    next byte beat. Mednafen also splits the access in ascending address
//!    order (\[1]\[2]). Treat it as two ordered latch changes. The physical
//!    visibility and spacing of those edges remain U-1350.
//! 2. **Effective DAC resolution.** ares retains all eight unsigned bits
//!    and maps 0–255 linearly to 0–1 per side. Mednafen also uses the full
//!    byte in its DAC deltas. MAME uses a generic 8-bit R-2R DAC and marks
//!    the actual part unknown. Some hardware summaries claim 6-bit DACs
//!    without establishing which bits matter (\[8]). Adopt the full-byte
//!    ares transfer for the emulator baseline. Converter topology, polarity
//!    and effective analog resolution on hardware remain U-1350
//!    (\[1]\[2]\[3]\[8]).
//! 3. **Hold.** Each byte replaces the addressed side's held code until the
//!    next write to that side. The two sides update independently. ares
//!    starts the holds at zero, accepts writes under either source selection
//!    and observes the latest held codes at its 192 kHz stream visit when DAC
//!    mode is selected. Mednafen applies a timestamped delta to that side's
//!    held voltage and MAME's generic DAC likewise holds its level. RACE's
//!    band-limited path applies a timestamped mono delta, while its fast
//!    path pushes a finite run of samples into a buffer. These models
//!    support a held-value baseline. The physical latch-to-output delay and
//!    analog decay through the output stage remain U-1350
//!    (\[1]\[2]\[3]\[4]).
//! 4. **Source selection and relative gain.** Use ares's exclusive PSG/DAC
//!    selection at `$B8` (single-source ares \[1]). Per side, ares takes
//!    one quarter of the sum of the four normalized PSG voices or the
//!    normalized DAC hold. This gives both modes unit nominal full-scale
//!    before its 20 Hz high-pass. A single fully open PSG voice at its high
//!    gate contributes a quarter of full DAC scale. MAME adds PSG and DAC
//!    per side with route coefficients 0.50 and 0.25, respectively, in
//!    its device units. Mednafen adds both paths and sets PSG to 0.30 and
//!    DAC to 0.40 in different synthesis units. RACE uses a mono additive
//!    output path. Those coefficients describe the emulators' gain
//!    conventions. The physical relative source gains and whether the
//!    sources can overlap remain U-1351 (\[1]\[2]\[3]\[4]).
//! 5. **Headphone and speaker routing.** Use independent L/R for the
//!    headphone baseline. The physical speaker is mono. The left/right
//!    fold weights, speaker versus headphone gain, jack switching,
//!    filters and clipping under load remain U-1351 (\[5]\[6]\[7]).
//!    For a provisional digital speaker projection, use an equal-weight
//!    average after source selection and deliver that value on both PCM
//!    channels. The average is a project model choice with unity gain for
//!    identical sides. It does not specify the hardware circuit. Keep the
//!    canonical stereo baseline independent of host headphone detection.
//!    The canonical `PcmBatch` is the headphone stereo. The speaker average
//!    is an optional presentation and stays out of the canonical digest.
//!
//! # Canonical 48 kHz projection
//!
//! Follow [ADR-0005 §4][canonical]. Run the source devices and mixer in
//! emulated time. At each native sound visit, use the PSG gates and
//! attenuation or the current DAC holds under the ares source selector.
//! Timestamp the bus writes and source changes so ordering across emulator
//! cuts is preserved. Use fixed-point gain and deterministic integer
//! filtering/rate conversion, then saturate once to signed 16-bit. Emit
//! indexed left/right pairs in `PcmBatch` with `rate=48_000` and `first`
//! identifying the first pair on the power-on grid.
//!
//! At 6.144 MHz the output period is exactly 128 master clocks. The PSG
//! visits every 32 master clocks, giving four visits per output period.
//! On the proposed 12.288 MHz scheduler grid, those periods are 256 and 64
//! ticks respectively. Use the same power-on phase across run cuts and
//! restore. Preserve the source/clock phase, holds, projection history and
//! pending interval state through save/load. The later sound implementation
//! must pin its output tie order, integer coefficients, rounding and sample
//! projection revision before freezing an exact PCM fixture. ares's 20 Hz
//! filter is model evidence for DC removal. The physical network has yet
//! to be measured (U-1351). DC removal is left to the host; it is not part
//! of the canonical projection.
//!
//! # Known unknowns
//!
//! - [U-1348] — CPU access gates and which state they reset or freeze.
//! - [U-1349] — PSG attenuation transfer and its dependence on load.
//! - [U-1350] — DAC side, effective bits, strobe timing and held transfer.
//! - [U-1351] — Mono fold, relative gains, source selection and analog response.
//!
//! # Indexed PCM fixture proposal
//!
//! Use a synthetic power-on trace on the 6.144 MHz master grid. First
//! verify silent startup. Then send a right-only DAC step through `$A2`
//! and a later left-only step through `$A3` while the source is DAC.
//! Use different magnitudes, include consecutive codes differing by one,
//! and leave gaps so the expected source hold can be checked on each side.
//! Test a word write with distinct bytes as well. For PSG mode, program
//! a stable Tone 0 period (for example 63 gives 1.5 kHz in ares), initially
//! unmute only its left attenuation, then swap sides. Switch back to DAC
//! without rewriting its prior values. Compare native source observations
//! and the indexed left/right PCM, including filter tails and symmetric
//! speaker output under the provisional speaker projection.
//!
//! Place repeated write and source-select cases at `t−1`, `t` and `t+1`
//! around a shared native/output deadline (for example master clock 512,
//! PCM index 4). Include two DAC writes inside one native period so the
//! ares visit samples only the last held value. Use the adopted NGP
//! scheduler tie order for the case at `t`. Assert contiguous indices at
//! the exact rate, and compare the same indexed pairs and digest across
//! uninterrupted, split and save/restore runs with a cut inside a partial
//! output interval. Generate expected PCM from the chosen integer
//! projection independently of the mixer under test. Mark the source
//! selection, DAC side and visit timing as `single-source (ares)`.
//!
//! # References
//!
//! 1. ares team, [ares at 99a40a48677075c4b6b120ef69c656fe48fbed98](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ngp).
//!    `ares/ngp/psg/psg.cpp:13–19,28–83`, `psg.hpp:22–32`,
//!    `serialization.cpp:1–7`, `ares/ngp/cpu/io.cpp:1–4,634–685,1470–1518`,
//!    `cpu.cpp:253–257`, `memory.cpp:141–164,326–330`,
//!    `ares/ngp/apu/memory.cpp:14–43` and `ares/ngp/system/system.hpp:43–47`.
//! 2. Mednafen team and Shay Green, [Mednafen at f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc](https://github.com/libretro-mirrors/mednafen-git/tree/f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc/src/ngp).
//!    `src/ngp/mem.cpp:367–414,506–510`, `sound.cpp:30–107`,
//!    `T6W28_Apu.cpp:232–258` and `Z80_interface.cpp:55–71`.
//! 3. MAME team, [MAME at c94e98df8fa5e863db1cd7eca379200a96936d6a](https://github.com/mamedev/mame/blob/c94e98df8fa5e863db1cd7eca379200a96936d6a/src/mame/snk/ngp.cpp).
//!    `src/mame/snk/ngp.cpp:233–258,285–331,558–562,588–609,852–902`.
//!    `src/devices/sound/dac.h:93–98,144–155,233–239` and
//!    `dac.cpp:68–77,87–114` describe the generic conversion device.
//! 4. RACE contributors, [libretro RACE at c660d9ab5aafb47aefff90182ca90d319ad9b077](https://github.com/libretro/RACE/tree/c660d9ab5aafb47aefff90182ca90d319ad9b077).
//!    `tlcs900h.c:227–279`, `race-memory.c:105–125`,
//!    `neopopsound.c:182–199,282–352` and `neopop_blip.c:75–89,190–225`.
//! 5. IGN, [Practical: NeoGeo Pocket Color, technical specifications](https://www.ign.com/articles/2000/09/16/neogeo-pocket-color).
//! 6. JAMMA Nation X, [Front Light DIY for NGPC, pp. 7 and 11](https://www.jamma-nation-x.com/jammax/files/light_ngpc.pdf).
//!    `RazorBeamz`, [Neo Geo Pocket Color Boot and BIOS Music,
//!    headphone-jack capture](https://www.youtube.com/watch?v=uZLQF7u5t9k).
//! 7. `KCUniversal`, [SNK Neo Geo Pocket, Audio Format](https://kcuniversal.net/video-gaming/video-gaming-reviews/snk-neo-geo-pocket).
//!    University of Bayreuth, [Neo Geo Pocket front layout, p. 55](https://medienwissenschaft.uni-bayreuth.de/wp-content/uploads/1994-2000-1.pdf#page=55).
//! 8. Game Tech Wiki, [Neo Geo Pocket Color, Specifications](https://www.gametechwiki.com/w/index.php/Neo_Geo_Pocket_Color).
//!    Neo Geo Pocket España's [SNK system programming archive](https://neogeopocket.es/articles/desarrollo-docs/system-programming/)
//!    identifies the PSG voices and the sound CPU and supplies no direct
//!    DAC transfer or board mixing table.
//!
//! Research provenance for S-NGP-SOUND (#323). The research author read
//! the cited ares, Mednafen, MAME and RACE sound-chip and board-audio source.
//! A separate clean-room author implements this audio path from the specs.
//!
//! [psg]: ../../top-psg/src/t6w28.rs
//! [canonical]: ../../../docs/adr/0005-presentation-enhancement-integrity.md#4-canonical-audio
//! [U-1348]: ../../../docs/unknowns/U-1348-ngp-sound-bus-gates.md
//! [U-1349]: ../../../docs/unknowns/U-1349-t6w28-attenuation-transfer.md
//! [U-1350]: ../../../docs/unknowns/U-1350-ngp-direct-dacs.md
//! [U-1351]: ../../../docs/unknowns/U-1351-ngp-analog-mix.md
