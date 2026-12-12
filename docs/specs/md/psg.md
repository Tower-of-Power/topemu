<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — md / PSG and board audio

- System / chip: `md` / `top-md-psg`, Sega VDP-integrated SN76489-compatible generator
- Status: reviewed, with hardware questions linked below
- Task: S42 (prior discussion, E2.7)

The PSG model produces four gated attenuation indices. The DAC mapping,
mono summation and board audio path convert these indices to output.
[VDP](vdp.md), [Z80](z80.md) and [68000](m68000.md) describe the bus,
test-register decode and reset domains. This behaviour spec follows the
[clean-room policy](../../process/CLEAN-ROOM.md).

## Sources

- **Sega** — [Genesis Technical Overview 1.00, p. 92 §IV](https://www.backoldgaming.com/data/medias/files/documents/Genesis_Technical_Overview.pdf)
  and [32X Technical Bulletin #22, 1994-09-23](https://drive.google.com/file/d/1B15s2VVDC7Ul_Ct_w2ygVig3JbY9Pnta/view).
- **Maxim** — [SMS Power SN76489 notes](https://www.smspower.org/Development/SN76489),
  including Charles MacDonald's Genesis noise sampling.
- **TI** — [SN76489AN datasheet, data transfer timing and attenuation](https://map.grauw.nl/resources/sound/texas_instruments_sn76489an.pdf).
- **Nuked-PSG** — [d15a168c67](https://github.com/nukeykt/Nuked-PSG/tree/d15a168c67),
  YM7101 die-derived reference. R42 software observations of this model
  carry `single-source` when standing alone.
- **Nuked-MD** — [594ca2a494](https://github.com/nukeykt/Nuked-MD/tree/594ca2a494),
  FC1004 system model with a YM7101-derived VDP implementation. It shares
  provenance with Nuked-PSG.
- **GPGX** — [2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d),
  paths below are relative to `core/`.
- **ares** — [1875ec6ec4](https://github.com/ares-emulator/ares/tree/1875ec6ec4).
  `sn76489.cpp/.hpp` are in `ares/component/audio/sn76489/`. Other ares
  paths below are relative to `ares/md/`.
- **BlastEm** — [930f80483cee](https://www.retrodev.com/repos/blastem/file/930f80483cee/genesis.c).
- **Kabuto** — [Mega Drive hardware notes, VDP debug register](https://www.plutiedev.com/mirror/kabuto-hardware-notes).
- **SEGAChips** — [1b378b45c8](https://github.com/emu-russia/SEGAChips/tree/1b378b45c8),
  board survey `MDRevisions/Models.md` and die work under `VDP/PSG/`.
- **MDFourier** — [measurement report §5](https://junkerhq.net/MDFourier/files/mdfourier.pdf)
  and [2020-06-14 MD/Sega CD recordings](https://junkerhq.net/MDFourier/).

## Variants and clocks

Use `psg-sega-vdp` as the base MD PSG profile, independently of the
selected analog board. Later ASIC behaviour is tracked in
[U-0004](../../unknowns/U-0004-md-integrated-asic-revision-differences.md).
Discrete TI parts are reference variants outside the MD profiles.
Maxim's noise captures show a 15-stage, 0/1-tap configuration on several
sampled discrete systems (`hw-measured` for those systems), and a distinct
0/4-tap case on the Tandy 1000. GPGX's discrete profile uses effective
period 1024 for register value zero (`single-source`, `sound/psg.c:96–112,269–278`).
TI's SN76489AN READY handshake takes about 32 input clocks (datasheet),
and GPGX models it as a Z80 wait on its SG-1000 path (`single-source`,
`memz80.c:733–751`).

### Discrete SN76489 and SN76489A

Nuked-PSG models only the YM7101 die, so these two parts are reference
variants built from secondary sources. Both use one discrete profile:
the ÷16 input divider (a ÷8 prescaler in front of the ÷2 tone stage),
period 0 counted as 1024, a 15-stage LFSR with white taps on the two
lowest stages, and the nominal 2 dB attenuation table. The READY window
is about 32 input clocks; MAME uses the same window for both parts. The
evidence is the TI SN76489AN datasheet (operation §§1–2 and 7, and the
SN76494N footnote: same chip without the ÷8 stage, 500 kHz maximum,
4 clocks per load), the [MAME `sn76496.cpp` header and device table at
`0392dc17be9b`](https://github.com/mamedev/mame/blob/0392dc17be9b018065f63bace3c2e473a69fb72a/src/devices/sound/sn76496.cpp),
and [Maxim's SMS Power notes](https://www.smspower.org/Development/SN76489)
(`consensus` for the shared profile).

| Difference | SN76489 (non-A, ≈1980–1982) | SN76489A / SN76489AN (1983 on) | Citation and confidence |
|---|---|---|---|
| Output polarity | Inverted. The summed chip output is the negative of the SN76489A's for the same state. | Not inverted | MAME header ("Its output is inverted" / "not inverted") and its `negate` flag on the SN76489 and SN94624 only; [Wikipedia SN76489, rev. 1373755338](https://en.wikipedia.org/w/index.php?title=Texas_Instruments_SN76489&oldid=1373755338) ("grows towards 0 V from 2.5 V"). MAME's 2010 changelog credits recorded samples. `single-source` (one documented lineage, no published capture). |
| Noise output stage | Output taken from the last feedback stage | Output taken one stage later | MAME header comment ("output on E" vs "output on F"). The same file's device constructors encode the A part as feedback mask `0x10000` with taps `0x04/0x08`, against `0x4000` with taps `0x01/0x02`. That is two extra stages, not one. The comment and the code disagree, so the delay is [U-0290](../../unknowns/U-0290-psg-sn76489-vs-sn76489a-noise-output-stage.md). |
| Input divider | ÷16 | ÷16 | MAME device table (divider 8 on both; the no-÷8 parts are SN94624 and SN76494) and the TI SN76494N footnote. Maxim's note that the datasheets list an "SN76489N" with a ÷2 divider and 500 kHz maximum conflicts with this. That conflict is in U-0290, and both parts keep ÷16 here. |
| Power-on registers | Not documented | MAME sets attenuation 0 (loud) at reset for non-Sega parts, tested on the SN76489A only. Maxim reports random power-on values on discrete chips. | `single-source` each; software must initialise both parts. |

Model the SN76489 as the SN76489A profile with its output negated. No
other difference is modelled. Polarity is inaudible alone. It matters
when the output is summed with another source or compared sample by
sample with a capture. Leave the noise output stage on the SN76489A
setting for both parts until U-0290 is settled.

| Quantity, normal operation | NTSC | PAL | Citation and confidence |
|---|---|---|---|
| Project master clock | 53 693 175 Hz | 53 203 424 Hz | [VDP](vdp.md), [Z80](z80.md) §10, `consensus` |
| PSG input clock | 3 579 545 Hz | ≈3 546 894.93 Hz | Master ÷15, ares `vdp/psg.cpp:6,40–42`, SEGAChips `VDP/PSG/PSG_WikiRus/clk.md` traces shared Z80/PSG clock, `consensus` |
| One visit to each channel | Every 240 master clocks (≈223 721.56 Hz) | Every 240 master clocks (≈221 680.93 Hz) | Input ÷16, GPGX `sound/psg.c:46–47`, ares `vdp/psg.cpp:6,17–32`, R42 divider probe, `consensus` |

A channel visit is one tone counter opportunity. A PSG input clock is
1/16 of that interval. Schedule writes and device events in master time.
Channel subphases and exact bus-to-effect latency remain open under
[U-0135](../../unknowns/U-0135-md-psg-write-stall-integrated.md).
The debug clock source is described separately below.

## Registers and write protocol

| Register | Contents |
|---|---|
| 0, 2, 4 | Tone0, Tone1, Tone2 period, each 10 bits |
| 1, 3, 5, 7 | Tone0, Tone1, Tone2, noise attenuation, each 4 bits. 0 is loudest, 15 is silent. |
| 6 | Noise control. Bits 1–0 select rate. Bit 2 selects white (1) or periodic (0). |

The register layout is `consensus` (Maxim, Registers, and Nuked-PSG
`ympsg.c:24–107`, GPGX `sound/psg.c:240–377`). The normal programming
interface issues writes. CPU read behaviour is a separate bus question.

| Byte | Effect when accepted | Citation and confidence |
|---|---|---|
| Bit 7 set | Bits 6–4 select and retain one register. Update tone bits 3–0, all four attenuation bits, or noise bits 2–0. | Maxim, Latch/Data Bytes, Nuked-PSG `ympsg.c:11–107`, GPGX `sound/psg.c:240–315`, `consensus` |
| Bit 7 clear, tone latched | Bits 5–0 replace tone bits 9–4. Bit 6 is ignored and the register selection persists. | Same sources and ares `sn76489.cpp:61–65`, `consensus` |
| Bit 7 clear, attenuation or noise latched | Replace the low 4 or 3 bits, respectively. The register selection persists. | Maxim, with SMS software examples, and the Nuked-PSG probe, `single-source` for MD volume data bytes given ares `sn76489.cpp:61–71` drops them. Noise data bytes are `consensus`. GPGX handles both. |

A latch byte is independently effective. A later data byte can change the
upper portion of an in-flight tone period. The register update and output
transition are distinct events. Nuked-PSG uses a write pipeline
(`ympsg.c:201–209,273–305`, `single-source`). Its optional buffered API
spaces queued writes by at least eight **input clocks** in its timebase
(`ympsg.c:342–397`, `ympsg.h:9`), a host API policy. Timestamp writes at
the scheduler's bus effect edge and retain bus order. A write-latency
approximation must remain identified as such. See
[U-0135](../../unknowns/U-0135-md-psg-write-stall-integrated.md) and
[U-0120](../../unknowns/U-0120-all-bus-effect-edge.md).

Data bit 6 of a tone data byte is ignored. In `t1-register-protocol`
and `t1-data-bit6`, the bytes `$40`, `$3F`, `$7F`, `$55` and `$6A` load
only bits 5–0. An attenuation data byte loads bits 3–0 and a noise data
byte loads bits 2–0 (`$7A` → 10, `$7D` → 5). (`single-source`, Nuked-PSG
`ympsg.c:24–107`, consistent with the `consensus` rows above.)

### Write pipeline phase (reference profile)

This is the phase convention the noise section refers to. The YM7101
reference model groups input clocks in fours. In each group, one
**register step** applies pending register data and advances the visit
index. The trace pin row exposes that index. Two input clocks later
comes the **visit step**: counter compare, sign update, noise-source
sample and LFSR shift or clear. The other two input clocks only accept
host bytes. Number input clocks from the write, so that clock 1 is the
first input clock after the byte is presented. Then:

1. The register selection of a latch byte (bit 7 set) changes on clock 1.
2. The register data takes effect on clock 1 if clock 1 is a register
   step, and on clock 2 otherwise. This covers tone, attenuation and
   noise-control data. In `t2-period-zero` every write follows this rule
   at all four phases.
3. Any accepted write to noise control (register 6), latch or data form,
   arms a clear. The first visit step on or after the data clock samples
   the newly selected source. It shifts the LFSR once if that sample is
   high and the previous sample, taken from the old source, was low. A
   source change can therefore clock the LFSR one last time before the
   clear. The next visit step after that clears the LFSR to zero. The
   seed is injected on the next sampled rising edge after the clear, as
   described under Noise channel.

| Register step falls on clock | Data clock | Pre-clear sample on clock | LFSR clear on clock |
|---:|---:|---:|---:|
| 1 | 1 | 3 | 7 |
| 2 | 2 | 4 | 8 |
| 3 | 2 | 5 | 9 |
| 4 | 2 | 2 | 6 |

The clear time cycles with period 4. Whether a pre-clear shift happens
also depends on the selected source's phase, so a whole LFSR sequence
repeats only for writes 8 clocks apart in the cited sweep. Example from
`t3-noise-write-phase`: the rate-3 → rate-0 write of
`t3-noise-rate3-phase` (LFSR `$0002`), slipped 3 input clocks, has its
register step on clock 2. The LFSR shifts to `$0004` on clock 4 and
clears on clock 8. Slips 0, 1 and 2 clear on clocks 7, 6 and 9. Slips 14
and 15 show no pre-clear shift, because the new source was not rising.
Rewriting the same control value with no source change (part 2 of that
script) clears on the same schedule. (`single-source`, Nuked-PSG
`ympsg.c:109–135,198–214,273–305`, die-derived.) Silicon latency is still
[U-0135](../../unknowns/U-0135-md-psg-write-stall-integrated.md), and the
source-switch shift is
[U-0132](../../unknowns/U-0132-md-psg-counter-compare-semantics.md).
A fixed delay from acceptance to clear is an approximation of this
reference. It matches only one of the four phases.

### Reset

| State or reset source | Evidence and confidence |
|---|---|
| All tones at period 0, noise control 0, all channels initially quiet | ares `sn76489.hpp:17–44` and Nuked-PSG `ympsg.c:24–107,256–270` initialise attenuation 15. GPGX `sound/psg.c:115–137` instead zeroes stored attenuation and channel gain/output. Audible quiet and zero tone/noise registers agree across models (`consensus`). Exact externally observable startup state is [U-0130](../../unknowns/U-0130-md-psg-reset-latch-and-coupling.md). |
| First data byte after power-on | GPGX reports register 3 (Tone1 attenuation in zero-based naming) on **315-5313A only** (`sound/psg.c:133–134`). ares `sn76489.cpp:74–79` and the Nuked-PSG vector select register 0. Scope GPGX's `single-source` observation to that chip. No family-wide latch default follows from these sources. |
| Z80 RESET via `$A11200` | [Z80 §13, B-04](z80.md) separates the Z80/FM reset path from PSG; its PSG conclusion is `consensus` of cited system models. |
| 68000 RESET instruction | [68000 reset behaviour](m68000.md) traces this instruction on FC1004. The VDP/PSG reset domain is driven by system reset, separate from 68000 RESET output. `single-source`, Nuked-MD `md.c:104–108,142,178`, `fc1004.c:233–240,257–283`. Other boards are [U-0130](../../unknowns/U-0130-md-psg-reset-latch-and-coupling.md). |

Use attenuation 15 for deterministic initial quiet in the reference
profile. Apply PSG reset at the VDP/ASIC reset event. Leave the exact
counter/phase and first-data-byte behaviour provisional per board, using
the reported register-3 latch for the identified 315-5313A profile and
the Nuked-PSG register-0 initialisation as the fallback.

#### Writes around an IC pulse (reference profile)

Clock numbers count input clocks from an IC edge or a write, as in
[Write pipeline phase](#write-pipeline-phase-reference-profile). An edge
or byte presented at trace time T is first seen by clock 1, which
produces trace row T+1. Register and visit steps are the ones defined
there. Two states come from IC. **Reset** copies the bus byte into every
register. **Mask** forces incoming data to the cleared values: 0, or 15 for an
attenuation. The **bus byte** is the
last byte presented, whether or not it was accepted. Every statement in
this subsection is `single-source` (Nuked-PSG
`ympsg.c:11–135,180–214,238–242,273–305`, die-derived). Each was checked row by row against `t5-ic-writes`, and
against a sweep of the same model over all four phases with writes 0–12
clocks from each edge. Silicon is
[U-0130](../../unknowns/U-0130-md-psg-reset-latch-and-coupling.md).

**1. Where IC is sampled.** The pin is taken in two places.

- An input-clock synchroniser takes the pin level on every input clock.
  The `flags` bit 0 of a trace row shows the synchroniser, so it changes
  on clock 1 at every phase. It does not gate reset or the mask. Its only
  effect is the step realignment at release (rule 4).
- Visit steps sample the pin for reset. Each register step sets reset
  from the most recent visit sample and the mask from the sample before
  it. Reset and mask therefore change only on register steps. With the
  step phase undisturbed, that is two and six input clocks after the
  visit that sees the new level. The realignment at release can shorten
  the mask's lag to four (rule 4).

**2. Assertion.** Let v be the first visit step on or after clock 1.
Reset starts at the register step on clock v+2 and the mask at the
register step on clock v+6. Assertion does not move the step phase.

| Step on clock 1 after assertion | First visit sample | Reset from clock | Mask from clock |
|---|---:|---:|---:|
| visit | 1 | 3 | 7 |
| none, a visit follows | 2 | 4 | 8 |
| register | 3 | 5 | 9 |
| none, a register step follows | 4 | 6 | 10 |

In `t5-ic-writes` the assertion at T=1330 falls on a visit step (row
1330), which is clock 0. The first sample is at row 1334 (clock 4).
Reset starts at 1336 and the mask at 1340. The register step at row 1332
does nothing for IC.

**3. Reset before the mask (the broadcast).** For the four input clocks
from reset start to mask start, every input clock copies the current bus
byte into every register. Tone bits 3–0 take byte bits 3–0. Tone bits 9–4
take byte bits 5–0 only when byte bit 7 is clear; with bit 7 set they keep
their value. Attenuations take bits 3–0. Noise control takes bits 2–0 and
re-arms the LFSR clear. A byte presented before or during the pulse
becomes the bus byte at its clock 1, so:

- A byte whose data clock comes before reset start is applied normally
  first, then broadcast. This covers a byte presented on the assertion
  clock.
- A byte whose clock 1 falls inside the broadcast shows in every register
  from that clock to the clock before mask start. Its latch selection is
  taken, because the mask is not yet active.
- On the mask-start clock the latch selection of a byte with clock 1 on
  that clock is still taken. The selection is made at the start of the
  clock, before the step sets the mask. The register contents show only
  the mask values.

The T=1338 case is this rule. Clock 1 is row 1339, clock 9 of the pulse,
inside the 1336–1339 broadcast. `$A5` sets all four attenuations, the
three tone low nibbles and noise control to 5, and selects register 2.
The mask at 1340 forces 0 and 15. The selection stays 2 under the mask.
That trace row is the reference behaviour, not an artefact.

**4. Reset with the mask, and release.** From mask start while IC is
held, every input clock forces periods and noise control to 0 and
attenuations to 15, and the LFSR stays clear. After release:

- Clock 2 runs no step, whatever its old phase. The step phase restarts
  from the release edge. Visit steps fall on clocks 3, 7, 11, … and
  register steps on clocks 5, 9, 13, ….
- Reset ends at the register step on clock 5 at every phase.
- The mask ends on clock 5 if clock 1 was a visit step, because that
  visit already sampled IC low. Otherwise it ends on clock 9. On clocks
  5–8 the registers are no longer forced, but all incoming data is
  masked.

| Step on clock 1 after release | Reset ends on clock | Mask ends on clock (M) |
|---|---:|---:|
| visit | 5 | 5 |
| none or register | 5 | 9 |

**5. Which write is lost.** The mask changes inside the register step of
its clock. Work done at the start of a clock sees the mask from before
that clock's step. Work done by the step sees the new mask. So, for a
write with clock 1 and clock 2 as in the pipeline rules:

- The latch selection, taken at the start of clock 1, is kept only if
  clock 1 is after the mask ends.
- Data on clock 1, when clock 1 is a register step, is applied by that
  step. It lands if clock 1 is on or after M.
- Data on clock 2 is applied at the start of clock 2. It lands only if
  clock 2 is after M.

After release, register steps sit on clocks 5, 9, 13, …. A write
presented w clocks after release (clock 1 = w+1) therefore ends as
follows:

| Write outcome | M = 5 | M = 9 |
|---|---|---|
| Lost | w ≤ 3 | w ≤ 7 |
| Data lands in the register selected **before** this write. A latch byte's own selection is dropped. | w = 4 | w = 8 |
| Lands normally | w ≥ 5 | w ≥ 9 |

A lost write still goes through the register path with its data forced
to zero. It stores 0 (15 for an attenuation) into the register that was
already selected, which holds that value after reset. If that register is
noise control, it also re-arms the LFSR clear. The byte stays as the bus
byte, and the next assertion broadcasts it. The same holds for a byte
written under the mask while IC is held.

The trace cases:

- Release at T=643: clock 1 (row 644) is a visit step, so M = 5 (row
  648). Reset and mask end together there. The write at T=646 (w = 3)
  has clock 2 at row 648. That data is applied at the start of the
  clock, before the step clears the mask, so it is lost.
- Release at T=1028: M = 9 (row 1037). The write at T=1036 (w = 8) has
  clock 1 on that register step. The data lands in the step (attenuation
  0 goes from 15 to 12). Its selection is dropped. `$9C` selects register 1,
  which was already selected, so the trace cannot show the drop.
- The other cases are lost at w = 0–2 and 4–6 (M = 9). They land at
  w = 7 and 11 (M = 5) and at w = 9 and 10 (M = 9). The trace's split,
  0–6 lost and 7 on applied, comes from this script's mix of phases. It
  is not a fixed delay. A write 7 clocks after a release with M = 9 is
  lost.

## Tone channels

With a stable period `N ≥ 1`, a tone flips every `N` channel visits,
giving `PSG input Hz / (32 × N)` full square-wave cycles per second.
At NTSC, `$0FE` gives 440.4 Hz, `$3FF` gives 109.3 Hz, and `$001` gives
111 860.8 Hz (`consensus`, Maxim, Tone Frequencies, and the timer paths in
Nuked-PSG `ympsg.c:140–186`, ares `sn76489.cpp:22–27`, GPGX
`sound/psg.c:269–278,480–507`).

- **Zero and one.** Both flip once every 16 input clocks in the Sega
  models (`consensus` for period equivalence). R42 observed the raw
  transitions from Nuked-PSG, GPGX's event intervals and ares's counter
  imply the same edges. Maxim also describes a constant output at zero
  or one (Tone Frequencies, `single-source` wording). Use the toggling waveform for the reference model. Suppressing
  that carrier with an appropriate audio filter leaves half the selected
  amplitude on average, so volume writes can carry a baseband signal.
  The half-amplitude result follows from the model's duty cycle.
  `t2-period-zero` adds timed coverage: all three tones at period 0, live
  changes 0 → `$3FF` → 0 and 2 → 0 → 1 at four input-clock phases, and
  rate-3 noise driven by Tone2 at period 0. A period-0 tone flips on
  every visit to that channel. A change into or out of period 0 follows
  the live compare below from the data clock in the pipeline section.
- **Period changes and counter phase.** For the reference profile use
  the YM7101 die-derived model's live compare. The running elapsed count
  is retained on a period write. At the next channel compare, the live
  period can shorten or extend the current half-cycle. Once elapsed
  count meets or exceeds the period, schedule a flip and begin counting
  the next interval. Nuked-PSG `ympsg.c:140–186` and R42's 8→4 and 8→12
  vectors support this (`single-source`). ares and GPGX preserve the
  already scheduled edge. Exact phase and coverage across ASICs are
  [U-0132](../../unknowns/U-0132-md-psg-counter-compare-semantics.md).
- **Attenuation changes.** Once effective, attenuation affects the
  currently active output level without waiting for the next tone edge
  (`consensus`, Nuked-PSG `ympsg.c:216–236` and GPGX
  `sound/psg.c:320–369`). Bus-to-effect timing is
  [U-0135](../../unknowns/U-0135-md-psg-write-stall-integrated.md).

## Noise channel

The selected clock signal shifts the LFSR once per rising edge. Fixed
rates use the noise timer, whose phase toggles each time its interval
expires. The steady-state rates below are `consensus` (Maxim, Noise
Channels, ares `sn76489.cpp:29–35`, GPGX `sound/psg.c:289–304,510–540`,
Nuked-PSG `ympsg.c:109–166`).

| Bits 1–0 | Source | NTSC shift rate |
|---|---|---|
| 00 | Noise timer, flip every 16 visits | ≈6 991.3 Hz |
| 01 | Noise timer, flip every 32 visits | ≈3 495.6 Hz |
| 10 | Noise timer, flip every 64 visits | ≈1 747.8 Hz |
| 11 | Tone2 rising edges in the reference model | **Tone2's full square-wave frequency**, regardless of Tone2 attenuation |

For rate 3, Nuked-PSG selects Tone2's actual polarity, including phase
changes. GPGX copies the period and scheduled edge on selection, and
ares copies only the period. Use the direct edge connection for the
reference profile (`single-source`, Nuked-PSG `ympsg.c:113–135`).
Transition phase and any ASIC variation are
[U-0132](../../unknowns/U-0132-md-psg-counter-compare-semantics.md).
With fixed Tone2 period, rate-3 periodic noise repeats at the tone
frequency divided by 16, about 6.83–6 991.30 Hz at NTSC.

- **Sequence.** The Sega sequence uses 16 stages. Written as a right
  shift, white feedback is XOR of bits 0 and 3 and periodic feedback
  recirculates bit 0. Periodic output has one high per 16 shifts.
  `hw-measured` for the Genesis noise pattern in Maxim's LFSR section,
  credited to Charles MacDonald. For phase-sensitive digital comparisons
  use the [write pipeline phase](#write-pipeline-phase-reference-profile)
  convention.
- **Reset and output phase.** Both write forms targeting noise control
  restart the generator (`consensus`, GPGX `sound/psg.c:289–315`,
  ares `sn76489.cpp:55–69`, Nuked-PSG `ympsg.c:102–105,122–135,201–213`).
  GPGX reseeds and schedules a low output. ares reseeds and leaves its
  current output bit until the next shift. The Nuked reference clears to
  zero, injects the seed on the next selected rising edge and, in its
  left-shift convention, presents bit 14 via a separate output latch.
  Bit 15 is one of the feedback taps. For the YM7101 reference profile
  preserve this reset-to-output phase (`single-source`, R42 probe with
  nonzero output before each reset). Compare aligned output traces, as
  a seed-only vector can miss a one-shift phase error.

## Volume, DAC and test registers

Independent references agree on a single mono PSG mix with attenuation
15 silent in normal operation (`consensus`, ares `vdp/psg.cpp:4–8,17–32,46–49`,
GPGX `sound/sound.c:356–365`, and Nuked-PSG `ympsg.c:216–235,308–334`).
SEGAChips `VDP/PSG/PSG_WikiEng/dac.md` traces four DAC sections to the
same SOUND terminal (`hw-measured` die topology). Linear summation of
normalised nonnegative channel levels is a reference model convention.
DC coupling and output gain are modelled in the analog path.

| Attenuation mapping | Evidence and applicability |
|---|---|
| Nominal 2 dB steps, normalized level `10^(−index/10)` for 0–14, zero for 15 | TI documents this for the discrete SN76489AN. Maxim reports roughly 2 dB spacing at the MD output (`single-source`, board observation without a revision-specific step table). GPGX uses the ideal progression, and ares approximates it with half amplitude per 6 dB. |
| Nuked-PSG YM7101 coefficients | `single-source` reference profile. `ympsg.c:7–9` and the isolated output sweep give 0.772 at index 1, 0.009 at 14 and zero at 15. The sources inspected give no calibration or measured per-step voltage provenance for these coefficients. Use these coefficients for the YM7101 reference profile and keep the ideal table as a comparison profile. Direct transfer and load dependence are [U-0136](../../unknowns/U-0136-md-psg-dac-transfer.md). |

| Test selection | Evidence and handling |
|---|---|
| Index 0, bit 9 enables volume override, bits 11–10 choose Tone0, Tone1, Tone2, noise | Kabuto credits the hardware result to other investigators, as summarized in [VDP §Debug register](vdp.md#debug-register). Nuked-MD `vdp.c:6001–6004,6210–6243` and Nuked-PSG `ympsg.c:216–235,308–338` select one DAC contribution, with a different baseline for disabled sections. ares `vdp/io.cpp:88–96`, `vdp/psg.cpp:17–32` instead replicates the selected index across its four mixer inputs. Use the VDP to select the override. Absolute gain and coverage are [U-0133](../../unknowns/U-0133-md-psg-test-register-clock-bit.md). |
| Index 1, bit 0 selects the alternate Z80/PSG input clock | BlastEm `genesis.c:1121–1132` switches from master ÷15 to ÷7 for Z80 and PSG input. Nuked-MD `fc1004.c:233–240,279–283`, `vdp.c:80–96` selects external VCLK in its FC1004 wiring. R42 verified the normal divider and external mux in isolation. Agreement is `consensus` for those models, with hardware revision coverage and switching edges [U-0133](../../unknowns/U-0133-md-psg-test-register-clock-bit.md). |

## Access paths and timing

| Writer | Access and effect | Evidence and confidence |
|---|---|---|
| 68000 byte | `$C00011` and `$C00013/15/17` send a byte. The corresponding upper-lane (even) writes are ignored in the reference decode. | Primary address `official` (Sega p. 92). Mirrors and lower-lane selection supported by ares `vdp/io.cpp:72–76`, GPGX `mem68k.c:1474–1484`, [VDP §Address map](vdp.md#address-map), and Nuked-MD `vdp.c:550–560,626–627` (three model sources). BlastEm `genesis.c:1119–1122,1147–1149` passes zero on the even byte path, so keep that divergence visible. |
| 68000 word | Write at even `$C00010/12/14/16`. Only D7–D0 reaches the PSG, as one write. | `consensus`, ares `vdp/io.cpp:72–76` and GPGX `mem68k.c:1522–1526`; ordinary 68000 alignment rules apply. |
| Z80 memory | `$7F11` and `$7F13/15/17`, in the `$7F00–$7F1F` VDP window. Follow Z80 §11's odd-only interim decode. | Primary address `official` (Sega p. 92). ares `apu/bus.cpp:17–30,58–77` and GPGX `membnk.c:279–305` select the byte lane. BlastEm `genesis.c:1152–1174` accepts even addresses too. Exact lane behaviour across revisions is [U-0135](../../unknowns/U-0135-md-psg-write-stall-integrated.md). |
| Z80 I/O | No MD-mode programming path at `$40/$41`. | `consensus`, ares `apu/bus.cpp:80–87` and GPGX's separate MD and SG/SMS I/O paths in `memz80.c` and `system.c`. |

Sega says either CPU can access the PSG and that software must coordinate
the accesses (`official`, p. 92). [VDP §FIFO stalls](vdp.md#fifo-stalls-and-the-cpu) excludes PSG writes from
the VRAM FIFO. The project Z80 model still charges the shared-bus penalty
in [Z80 §14.3](z80.md#143-z80-access-to-the-68000-bus-bank-window-and-7fxx).
GPGX `memz80.c:95–112,187–194` adds the common delay and DMA handling,
and ares `apu/bus.cpp:58–77` waits/acquires the same bus. A PSG-specific
extra wait has no established value. Until
[U-0135](../../unknowns/U-0135-md-psg-write-stall-integrated.md) is
measured, add no PSG-specific stall on top of the shared-bus rules.
Sega's 32X Technical Bulletin #22 documents an additional composition
hazard (`official`): when a Z80 PSG access ends, the current bank
address can briefly appear with access still active. Sega cautions
against banks in `$000000–$3FFFFF` and `$840000–$9FFFFF` with 32X attached.

**Reads.** Ordinary PSG-port reads are [U-0131](../../unknowns/U-0131-md-psg-read-deadlock.md).
GPGX invokes lockup handlers on both CPUs (unless force-DTACK is enabled).
BlastEm freezes its 68000 path and its direct Z80 VDP-read path returns
`$FF` for offsets above the HV port. ares returns its input bus value
despite a deadlock comment. The Nuked-PSG packed attenuation API models
an internal observation, and Nuked-MD gates similar data through a VDP
debug path. That API returns the four gated attenuation codes packed
with channel 3 in the low nibble, the same word as the trace pin row. It
does not change chip state: `t7-model-reads` gives identical pin rows with
and without its 27 reads, including reads under the volume override.
It is a model observation, not a CPU bus result. There is no demonstrated
normal readback. For the interim
normal path use a 68000 lockup and use Z80 §20 D-7's provisional `$FF`
for direct Z80 reads, with hardware confidence `unknown` on both.
[U-0131](../../unknowns/U-0131-md-psg-read-deadlock.md) has exact source ranges.
The VDP spec's residue measurements cover other addresses.

## Board audio

### Baseline relative level

Use the US Model 1 VA3 headphone recording as the midband balance target
for the discrete YM2612 + Sega PSG development profile. The original
fit averaged the FM slot pins at 32 PCM units per pin unit and scaled
the filtered PSG sum by
32767/48000 PCM units per milli-level. A single PSG channel at zero
attenuation then spanned 682 PCM units. The [adopted canonical output
level](audio-mix-profiles.md#canonical-md-output-level) scales both
sources by 79/15 before rounding. The measurements below use the
original units.

The table gives the **left-channel FM fundamental amplitude divided by
the left-channel PSG fundamental amplitude** from each recording.
The FM left patch is panned left, a different piano patch plays on the
right, and the isolated PSG tone is mono at attenuation 0. Both amplitudes
use the same recording gain. The near-frequency pairs reduce sensitivity
to the output filter.

| Recording or projection | FM 506 Hz / PSG 502 Hz | FM 1012 Hz / PSG 1008 Hz | FM 1517 Hz / PSG 1512 Hz |
|---|---:|---:|---:|
| A-MD1UTVA3-M192, US Model 1 VA3 headphone | 1.168 | 1.181 | 1.231 |
| A-MD1JJVA6_M192, JP Model 1 VA6 headphone | 1.238 | 1.252 | 1.296 |
| A-MD2UCVA18_M192, US Model 2 VA1.8 AV | 1.288 | 1.349 | 1.393 |
| Development FM ×32, former PSG 32767/4000 | 0.0972 | 0.0985 | 0.0980 |
| Same FM, PSG 32767/48000 | 1.166 | 1.182 | 1.176 |

To reproduce the recording rows, use the June 2020 files below. Mark the
rising edge of the first sync pulse. FM starts 40 NTSC fields later and
lasts 96 notes of 20 fields each. Pair zero-based FM blocks 43, 55 and
62 with PSG blocks 0, 1 and 2. In each block take fields [5, 11),
remove the mean, apply a Hann window and measure the peak spectral
amplitude at the indicated fundamental (2 × FFT magnitude / window sum).
Decode to 48 kHz stereo. Zero-pad to 131072 points and use the largest
magnitude bin within 3% of the indicated frequency without peak interpolation. For example,
the VA3 left channel at the middle pair gives amplitudes 0.06607 and
0.05594 relative to digital full scale. These within-recording ratios
are `hw-measured` for the named specimens. [Recordings](https://junkerhq.net/MDFourier/files/MDFourier-Genesis-SegaCD-Recordings-14062020.zip),
[board and connector identification, Table 5.1](https://junkerhq.net/MDFourier/mdfourier.html).

The [board mix profiles](audio-mix-profiles.md) table is also the host
schema's data source. Apply each integer source gain after computing its
VA3 contribution, sum stereo expansion, then saturate once. Muting an FM
voice removes its pin slots while preserving the original averaging count.
DAC mode attributes channel 6 to the DAC control. Muting PSG sections
removes them before the FIR. MACH v3 carries unscaled partial pin sums and
64 native per-section PSG levels. Prior Files keep their aggregate history.
Newly isolated stems acquire their full history within 64 native samples.
Host settings persist across loads and never enter the File.

For the model comparison, drive the OPN2 with the generator's patches,
note order, pan and 16-field key holds. Sum its discrete pins over
each 24-slot frame and apply the board FM gain. The left fundamentals
measure 506.8, 513.5 and 511.2 PCM units respectively. A 50% square
alternating between 0 and 8191.75 has fundamental amplitude
2 × 8191.75 / π, about 5215. Its digital low-pass is in the passband
at these frequencies. The first two VA3 ratios require dividing the
former PSG gain by 12.015 and 11.995 respectively. The third pair is a
held-out check, about 0.4 dB below the VA3 observation. This relative
gain fit is `single-source`. Absolute voltage, load, broadband response,
and the transfer for other boards remain in U-0007.
[240p Test Suite generator, 2020-06-14 tree](https://github.com/ArtemioUrbina/240pTestSuite/blob/5f55ddaa9daafef48aded7b09dd98102657bc44b/240psuite/Genesis/240p/mdfourier.c).

### Signal path and board variants

The development mixer applies the digital low-pass and fractional sample
timing of [ADR-0005 §4](../../adr/0005-presentation-enhancement-integrity.md#4-canonical-audio)
to the combined PSG stem, including noise and test output. The chip still
exposes the native gate transitions specified above. A steady 50% tone
above the output Nyquist limit should contribute its mean level. This is
a rate-conversion requirement derived from the tone model.

Use separately selectable PSG/DAC and board profiles. Preserve FM, mono
PSG, stereo Mega CD audio and stereo 32X PWM as individually routed
inputs. A profile may define source gains, pre-mix filters, mix stages,
output filters and output gains, with bypass for comparisons. This is a
model interface. The topology, calibration and most output characteristics
are [U-0007](../../unknowns/U-0007-md-analog-audio-per-board.md).

| Board | FM / PSG host | Citation and confidence |
|---|---|---|
| Model 1 VA0–VA3 | Discrete YM2612 / YM7101 | SEGAChips `MDRevisions/Models.md:7–10`, `single-source` survey |
| Model 1 VA4–VA6.8 | Discrete YM2612 / YM7101 or FC1001 | SEGAChips `Models.md:11–15`, `single-source` revision range. Sega [PAL-G maintenance manual, service parts and VA4 schematic](https://gamesx.com/files/Mega_Drive_Maintenance_Manual_-_PAL-G%2C_August%2C_1992%2C_Rev._A.pdf) lists 315-5313 and 315-5313A as YM7101 and FC1001 (`official`). |
| Model 1 VA7 | Integrated FM / FC1004 | SEGAChips `Models.md:16`, `single-source` |
| Model 2 VA0, VA1, VA1.8, VA3 | Integrated FM / FC1004, with FF1004 reported for VA1.8 and VA3 | SEGAChips `Models.md:22–27`, `single-source`; MDFourier §5.6 identifies integrated FM on its VA1.8 test unit. |
| Model 2 VA2, VA2.3 | Discrete YM2612 / T9N13BF, with TC6158AF also reported for VA2.3 | SEGAChips `Models.md:25–26`, Kabuto notes #4, `single-source` board identification |
| Model 2 VA4, Genesis 3 VA1 | Integrated / FJ3002 | SEGAChips `Models.md:28,34`, `single-source` survey |
| Genesis 3 VA2 | Integrated / FQ8007 | SEGAChips `Models.md:35`, `single-source` |
| CDX/Multi-Mega, Wondermega variants, LaserActive, Aiwa, Nomad, Teradrive, Mega Jet | FC1004 on the combined systems listed, FF1004 on Nomad, discrete YM3438 and YM7101 on Teradrive, possible FC1004 on Mega Jet | SEGAChips `Models.md:41–49`, `single-source` survey |

- **Levels and filters.** GPGX documents a VA4 MD1 tuning using its own
  PSG units and 1.5× preamp (`sound/psg.c:47–50`). ares applies gain
  0.625 to its four-channel average after selecting an HP 20 Hz and LP
  2840 Hz on the PSG stream (`vdp/psg.cpp:4–8,17–32`). These are
  `single-source` emulator tunings in different gain domains. The
  [SpritesMind schematic estimate](https://gendev.spritesmind.net/forum/viewtopic.php?p=10975)
  quotes 0.0431/1.0/0.0468 without a reproducible revision, loading and
  reference-node derivation (`single-source`). The baseline measurement above supplies
  a midband balance. U-0007 tracks the remaining board calibration.
- **Outputs.** Sega's PAL-G maintenance manual audio check confirms a
  stereo headphone output and slider. MDFourier §5.2 compares the VA3's
  stereo headphone and mono AV outputs, §5.7 compares Nomad headphone
  and AV, and §5.10 compares CDX headphone and line. These are
  `hw-measured` for the tested units and settings. A single shared
  transfer function with two gains cannot reproduce all those responses.
  Absolute gain and clipping under known loads are
  [U-0134](../../unknowns/U-0134-md-board-headphone-vs-av-gain.md).
- **Expansion paths.** Sega [32X service manual No. 012](https://segaretro.org/images/b/bd/Genesis32XUSManual.pdf),
  block diagram and audio circuitry, distinguishes PWM and the adapter
  output path (`official`). The [32X user manual, audio connections](https://manualzz.com/doc/6987801/sega-genesis-32x-system-video-game-user-manual)
  treats the external mixing cable as an output/setup choice. MDFourier
  §5.14 measures different CD-DA responses on VA3 and Model 2 VA1.8
  (`hw-measured`, two configurations). Quote the measured connector and
  configuration. The routing model keeps the expansion sources separate. Per-source routing, gains and filters stay open
  under U-0007. For a composition without an attached source, supply zero
  for its model input.

## Test plan

| Test | Observable and oracle | Confidence |
|---|---|---|
| T1 Register protocol | Synthetic bytes through the normal writer. Check attenuation data, tone low/high halves, ignored tone data bit 6 (`t1-data-bit6`) and retained selection against Nuked-PSG and GPGX. | `single-source` for the MD attenuation-data edge case, `consensus` for matching common paths |
| T2 Tone divider and period 0/1 | Count raw per-channel edges in input clocks at 0, 1, 2 and a long period. Separate baseband sample tests from raw edge tests. | `consensus` stable Sega rule |
| T3 Noise | Compare shift intervals, output phase and reset while already high, at all four rates and in both modes. Include period changes after selecting Tone2, and noise-control writes at every input-clock phase (`t3-noise-write-phase`). | `hw-measured` for Genesis sequence shape, `single-source` for Nuked reference phase |
| T4 Volume | Step all attenuation values while one tone is high. Use the software table as an oracle for its own profile, then sweep the chip output and board outputs on hardware. | `single-source` software, see U-0136 |
| T5 Reset | Issue a bare data byte before any PSG initialisation. Capture a branch-specific hardware trace following each candidate reset, accounting for firmware writes. Write during, at, and just after an IC pulse (`t5-ic-writes`). | `single-source` 315-5313A latch report; `unknown` across boards |
| T6 Live compare and rate 3 | Shorten and lengthen a half-cycle early and late. Switch noise to and from Tone2 while its phase differs from the fixed-rate source. | `single-source` model oracle, see U-0132 |
| T7 Bus access | Exercise each lane and mirror with distinct data. Capture DTACK and Z80 wait/arbiter activity independently of audio. Use separate reset-recoverable probes for reads. | `official` primary addresses, `unknown` for open bus questions |
| T8 Board outputs | Match MDFourier's board, connector, settings, capture and comparison procedure. Use additional level sweeps for gain and clipping. | `hw-measured` where matched to recordings |
| T9 Expansion audio | Isolate CD-DA, PCM and PWM on each connector. Compare known combined captures and compare source gain/response with MD audio silenced. | `hw-measured` for published CD-DA comparisons, `unknown` elsewhere |
| T10 Sample playback | Send a sequence of attenuation steps at period 1. Verify the baseband modulation with a bandwidth-limited renderer. | Derived from the tested model |

PSG audio tests on a real CPU need an observation channel, such as analog
capture or an internal probe. A bare ROM can emit timed stimuli and
completion markers. Emulator tests can compare internal state directly.
The test-ROM census §2.7 found no
dedicated register-level PSG hardware golden. MDFourier supplies board
output recordings and covers the paths present in each recording. The
[240p Test Suite PSG sweep](https://github.com/ArtemioUrbina/240pTestSuite/blob/9d64456e11493de710b3d03f1f8f96fe42f27b59/240psuite/Genesis/240p/mdfourier.c#L418-L480)
uses maximum attenuation-envelope level for tones and also exercises a
noise envelope. Dedicated stimuli are still needed to isolate the tone
DAC's individual voltage steps.

## Revision history

- 2026-11-30, muse-wonder-1.0 — S42 draft.
- 2026-11-30, GPT-6.2-Sol — R42 independent verification. Corrected
  protocol evidence, reset domains, tone/noise phase, read and write bus
  semantics, debug clocks, DAC provenance and board-output evidence.
- 2026-11-30, Claude Opus 5.5 — 3de-spec, spec/oracle side, from the
  grok-4.7 PSG crate review (`docs/research/reviews/3d-psg-review-grok.md`,
  F1–F3), rechecked in Nuked-PSG `d15a168`. Added the write pipeline phase
  convention that the noise section referred to but never stated:
  register and visit steps, data clock 1 or 2, pre-clear sample and LFSR
  clear at 7, 8, 9 or 6 input clocks by phase. Added the discrete
  SN76489 versus SN76489A table (polarity modelled, noise output stage
  filed as U-0290, divider kept ÷16). Added behaviour for writes around
  IC, the side-effect-free model read word, and tone data bit 6. New
  traces `t1-data-bit6`, `t2-period-zero`, `t3-noise-write-phase`,
  `t5-ic-writes` and `t7-model-reads`; the existing ten are unchanged.
- 2026-11-30, Claude Opus 5.5 — PSG-IC-Q, answer to the crate
  implementer's question on IC phase. Replaced the writes-around-IC
  paragraph with rules per phase. They cover where IC is sampled (the
  synchroniser in trace flags bit 0 compared with the visit-step sample),
  when reset and mask start and end, the step realignment at release, and
  which write is lost, lands, or lands in the previous selection. They
  also cover what a byte does during the broadcast. Corrected the earlier
  claim that writes 0–6 clocks after release are lost and writes from 7
  clocks apply. That split is this script's phase mix. The rule is
  w ≤ 3 or w ≤ 7 lost, by phase. Checked against `t5-ic-writes`, whose
  rows match a replay on Nuked-PSG `d15a168`, and against a four-phase
  sweep of that model. No trace changed.
