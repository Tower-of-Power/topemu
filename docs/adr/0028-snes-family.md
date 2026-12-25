<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0028 — SNES as a native family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation,
  after the cross-family review below. Implemented by [#871] to [#900], all closed.
- Date: 2026-12-20
- Inputs: [M-SNES epic #651] (D1–D12), the five Phase 1 specs, the [firmware inventory], and the [Mesen2 oracle recipe].

## Context

The S-CPU bus, DMA and pixel fetches share a master clock. The S-SMP and
S-DSP run from a separate resonator and can change a latch between any two
master edges. The composition must continue from either clock's edge with
exactly the state, raster and audio a single uninterrupted run would have
produced. The native-family precedents are [SMS/GG], [Neo Geo CD], [Game Boy],
[3DO] and [Atari Lynx]. The Phase 1 module headers own the hardware rules
and evidence grades. This ADR defines how those devices compose and what
the host may claim.

The behavioral reference is Mesen2 at
`20ba206cef5ba207c21203176d02cb9f43dda9fb`. Record the build, effective
settings, explicit region and board/clock equivalence, controllers, starting
save data, firmware and fixture hashes, and capture phase. Use zeroed RAM
where configurable, stock timing, and frame skipping, extra scanlines,
overclock, cheats and run-ahead disabled. Compare with ares, bsnes v115 and
MAME. Use snes9x as a black box with compatibility tweaks excluded from
the contract. Mark emulator agreement separately from hardware measurement.
For unresolved divergences, take Mesen2's behavior with single-source
confidence, subject to the explicit Phase 1 exceptions identified below.
The research-side [Mesen2 oracle recipe] records which exports were
actually verified. Its end-frame hook is at VBlank entry, so align captures
by equivalent device phase before comparing. Shared Mesen tooling, ca65,
the SingleStepTests 65x harness and debugger generalization follow D12.

> **Note (2026-12-24).** The [clean-room policy](../process/CLEAN-ROOM.md), restated on 2026-12-23, lets anyone read any source. snes9x may therefore be read as well as run; no code is copied or transliterated and nothing of it is bundled. Its compatibility tweaks stay excluded from the contract.
Reuse the infrastructure landed first by M-SNES, M-NES or M-PCE. Copy no
reference source; whoever reads it may also implement, per the
[clean-room policy].

## Decision

### Family and device ownership

Construct `System<Snes>` in `top-core::snes`. The composition owns the 5A22
bus, refresh, DMA/HDMA, APU port interconnect, controllers, reset and
interrupt routing. The CPU crates expose resumable bus cycles and
continuations per [ADR-0004]. The W65C816 proposes pin-qualified cycles;
the board supplies their costs, grants, strobes and sampled interrupt
inputs. `top-sppu` owns the timed PPU ports and raster pipeline,
`top-spc700` the S-SMP, and `top-sdsp` the sequencer. The board coordinates
the APU's ARAM bus and `top-audio` owns the canonical projection. Resolve
media and firmware before constructing the machine. [CPU], [5A22], [PPU],
[S-SMP], [S-DSP], [cartridge resolution], [cartridge bus], [system rows].

Milestone 1 admits LoROM, HiROM and ExHiROM with SRAM, pads on both ports,
and the port-2 Super Multitap. It declares the matched-CIC profile and
defers CIC lockout emulation. Chip-bearing boards and unsupported
combinations fail before launch. The composition boundary allows XBAND
over a game, Super Game Boy as a cartridge device wrapping the Game Boy
core, and ordered media slots for BS-X and Sufami Turbo. Those devices
have their own later cuts. [M-SNES epic #651] D2, D11.

### 1. Two clocks and exact exclusive cuts

Reserve `DomainId::SnesMaster = 10` for the S-CPU master and
`DomainId::SnesApu = 11` for the resonator. Reserve
`top_bus::av::SourceId::SnesPpu = 10` and `SnesApu = 11`. Append
`GuestCpu::W65C816` and `GuestCpu::Spc700` for diagnostics, with current
append positions 6 and 7. The AV tags are distinct from observer source
IDs. Debugger processor instances have their own identity, even when a
future SA-1 reuses the W65C816 core. Future coprocessors append tags for
new CPU kinds where needed. Under D9, this ADR and later HACK IDs take
the next free values at their respective merges. Recheck all wire
reservations against `main` when [#876] merges. Existing tags keep their
values. The base-console unknown range is U-1500 through U-1599, and the
chips, extras, XBAND and tools range is U-3000 through U-3079. These
allocations are provisional until Phase 0 merges. [Domain tags], [AV tags],
[guest CPU types], [M-SNES epic #651].

Let `P/Q` denote the master frequency in Hz, reduced, and `A` the APU
frequency in Hz. NTSC uses `945,000,000/44 = 236,250,000/11 Hz`, equivalent
to `21,477,272 + 8/11 Hz`. PAL uses
`17,734,475 × 6/5 = 21,281,370 Hz`. Both clock lattices start at zero on
cold power-on. Warm reset may reset local dividers and raster state at
their specified phases and preserves the absolute clock origins, cut
ordering and 48 kHz grid. Set `g = gcd(A × Q, P)`, `r = A × Q/g`,
`s = P/g`. Each master tick is `r/s` APU ticks and each APU tick is
`s/r` master ticks. The table covers every named row in the [system rows]
spec. Mesen2's integer NTSC master rate is a reference deviation
([U-1585]).

| Board rows | APU Hz | `g` | `r/s` APU per master tick | `s/r` master per APU tick |
| --- | ---: | ---: | ---: | ---: |
| `ntsc-3chip-213`, `ntsc-shvc-111`, `ntsc-shvc-211`, `ntsc-3chip-212`, `ntsc-1chip-213`, `ntsc-jr-213` | 24,576,000 | 6,000 | 45,056/39,375 | 39,375/45,056 |
| `ntsc-3chip-213-32040` | 24,606,720 | 2,160 | 125,312/109,375 | 109,375/125,312 |
| `pal-3chip-213`, `pal-1chip-213` | 24,576,000 | 30 | 819,200/709,379 | 709,379/819,200 |
| `pal-3chip-213-32040` | 24,606,720 | 30 | 820,224/709,379 | 709,379/820,224 |

A comparison of master edge `m` and APU edge `a` compares `m*r`
and `a*s` in `u128`. Divide an edge's product by the other coefficient
to obtain its exact quotient and remainder in the destination clock.
Floor is the quotient, ceiling adds one on nonzero remainder, and strict
successor always adds one. Exact alignment succeeds only at remainder
zero. These operations determine deadlines and adjacent edges. The cut
itself retains its originating instant. Use checked edge increments,
then check results against the live range before narrowing or scheduling.
For example, nominal NTSC master edge 1 has APU coordinate
`1 + 5,681/39,375`. APU edge 2 has master coordinate
`1 + 33,694/45,056`. At master edge 39,375 the APU coordinate is
exactly 45,056. Its strict successor is APU edge 45,057, which
falls before master edge 39,376.

Let `H = u64::MAX`. `H` ticks correspond to about 27,216.77 Julian
years on the NTSC master, 27,467.31 on the PAL master, 23,785.08 on the
nominal APU and 23,755.38 on the warm APU. The common run horizon is
`(SnesApu, H)` in each row, reserved as a terminal exclusive bound
with no phase or successor. Master edges at or beyond this instant
are outside the live range. Even using the full `u64` bound on both
operands, the largest comparison product is
`H × 820,224 = 15,130,462,211,114,343,263,861,760 < 2^84`.
Internal next-deadline selection may return the terminal for an
unreachable edge. Invalid public targets are rejected without mutation.
There is no scheduler grid common to the oscillators. The exact PAL warm
LCM including the output rate would be 436,387,260,672,000 Hz
(`u64` horizon about 11.74 hours). [ADR-0002] §§2, 7.

#### Cut encoding and debugger behavior

Use one domain-tagged `Time` as a discriminated union of two exact edge
coordinates. An APU-only cut is **`Time { domain: SnesApu, edge: a }`**,
even between master edges. On a shared edge, normalize the cut to
`SnesMaster` and retain each stop event's original tag. The initial cut
is `(SnesMaster, 0)`. The existing [snapshot cut wire] is one tag byte
followed by the unsigned 64-bit big-endian edge. A nominal NTSC
`(SnesApu, 2)` is `0B 00 00 00 00 00 00 00 02` with the reservations
above, and lies strictly between master edges 1 and 2. At that cut the
next master frontier can be 2, while APU work at 2 is still pending.
A saved cut preserves the coordinate, both pending frontiers and any
in-flight work. Decoders reject unknown tags. The SNES family also
rejects known foreign tags, out-of-range coordinates and noncanonical
shared-edge encodings in state images before publication or mutation.
A run target on a valid shared edge may use either tag and normalizes on
entry. Preserve semantic edge tags in observer records. Update the
shared decoders, snapshots, host API and its consumers in [#876].
[ADR-0013] §§1–3, [ADR-0003], [snapshot cut wire].

Every run retains `[from,T)` over the ordered union of the two edge
sets. No phase at `T` has executed at a returned cut, even on a tie.
A pre-effect stop requests the exact edge. An after-effect stop, or a
probe raised after that master's commit, requests the first representable
cut strictly after the event. For SNES this is the earlier of the two
domains' strict successors, canonicalized at equality. A stop request
carries the exact semantic edge, pending status and applicable receipts,
as in [ADR-0013]. Discovery may inspect the single instant at equality
on disposable state. Roll back any phase, observer record or output
outside the retained interval and use one-use resume keys only for
pending phases. Equality discovery must consider all eligible sources,
including when a probe ties a host target. Use stable source ranks
(S-CPU, S-SMP, then board/device sources in fixed ID order) to report
reasons, and preserve actual application order separately.

#### Same-instant policy, revision 1

This is the deterministic tie rule for equal rational instants.
Times assigned by the device specifications still apply. In particular,
a DMA request deadline, its bus grant, and the byte's effect are separate
edges, and a 5A22 interrupt comparator, flag, pin assertion and core
sample are separate phases.

| Order | Work due at `t` |
| --- | --- |
| 1 | Preserve pre-edge CPU interrupt samples due at `t` and close any canonical PCM interval ending there from the old signal. Apply timestamped host changes in acceptance order. System reset at this stage cancels stale tied transactions, latches and deadlines, then rearms the devices per their reset profiles. |
| 2 | Advance PPU deadlines through the due dot, including raster transitions, fetches, bus-gate changes, status and output. Run due APU device work, including DSP slots before the corresponding S-SMP effect and matured timer work. Take due 5A22 H/V counter, NMI and IRQ pipeline steps from the updated raster and pre-strobe register values. Sample due HDMA requests and refresh state for arbitration. |
| 3 | At a port window rollover, sample any read explicitly closing the previous window before committing its staged bytes, then expose matured bytes to the new window. Apply the remaining S-SMP strobes that do not sample main-to-APU latches, including outbound writes and `$F1` clears. An outbound write is visible to a tied S-CPU read. |
| 4 | Complete the granted main-bus strobes in board order. The PPU fetches and output due at `t` have used the old inputs. Apply read-side effects once. CPU and DMA/HDMA B-bus accesses to the APU use the same latch rules, including the early or deferred write window below. A DMA/HDMA opportunity does not manufacture a byte strobe. The board arbitrates HDMA before general DMA and CPU at the next eligible boundary, with the revision-specific completion collision and refresh rules in the [5A22] spec. |
| 5 | Sample S-SMP input reads assigned to the current port window. An early tied main write is visible to that sample. Reevaluate write-induced IRQ/NMI conditions and post-write locks as the board spec requires. The CPU settles with its designated sample and latched edges, observing newly changed pins at its next legal sample. Grant and start new cycles under the settled state. |

Subphase details of PPU access, APU port races and ARAM contention are
provisional where the specs cite [U-1521], [U-1551] and [U-1558].
Independent work may run in larger batches if the same canonical
application order can be recovered. An observer callback never sets
that order. [ADR-0002] §§3, 6–8, [PPU] §2, [5A22] §§3, 5, [S-SMP] §4.

The following witnesses use actual effect edges or synthetic bus
injection when a test needs an otherwise unavailable neighboring edge.
Compare the uninterrupted run to cuts at each of the three positions,
including ordered pending versus applied effects on resume.

| Collision | `t−1`, `t`, `t+1` witness |
| --- | --- |
| PPU fetch vs. CPU write | Mode 0, fine scroll zero, group 1 BG1 map fetch at H=11 (`t=44` on a normal line). A BG1SC write at `t−1` selects the new map for x=8–15. At `t` and `t+1` it keeps the old fetched word for that group. Group 2 sees the new map in all three cases. |
| HDMA request vs. enable write | Place a `$420C` enable around H-clock 1104 on an eligible line, with that channel initialized and ready. `t−1` participates in sampling the request at `t`. Enabling at `t` or later misses that request. Separately drive an HDMA PPU write at a due fetch/output edge and assert the same old-input rule as for a CPU write. Exercise a general DMA completion coincident with an HDMA request on Rev 1. |
| NMI/IRQ vs. a strobe or pin sample | On the first VBlank line, `$4210` reads at H-clock 1/2/3 return a clear flag before the assertion, then a set flag at both tied and later reads with the hold still active. At the H-clock 6 NMI enable sample, a `$4200.7` rising write at 5 enables the scheduled path. Writes at 6 or 7 use the write-induced path and its delay instead. For H/V IRQ with no hold or mask, pin samples one clock before and tied with assertion see the old level and a sample one clock later sees the asserted level. Test the `$4211` hold separately from the pin transition. |
| Main write vs. S-SMP input | Use an aligned instant at the early-window endpoint and sample the input there. A write one master tick earlier and one at equality both supply the new byte, while a write one master tick later leaves the sample old and stages for the next window. Separately tie an S-SMP outbound write to a main read. Reads before it see old, reads tied or after it see new. A tied write in each direction leaves both bytes intact. |

In [#876], stop on an APU-only synthetic edge and a nonzero shared
edge (first common pair `(m=s, a=r)`). Verify both native tags on the
shared-edge reports, exact wire encoding and ordering in both
comparison directions, canonical cut normalization, after-effect
successors and foreign-domain rejection. Save and restore at both
stops, then compare the continued machine and effect stream with an
uninterrupted run. Repeat with real port effects in [#887], including
an aligned pair with the local port phase arranged by the fixture.
Field pacing uses the exact durations in §5.

### 2. One PPU pipeline for Play and Exact

Advance the same fetch, compare, latch and output pipeline in both
modes. Exact exposes every relevant phase. Play can advance straight
to the next dependency or process several independent slots together.
Wake or catch up on every decoded PPU access by CPU, DMA or HDMA,
including open-bus reads with device-specific latch behavior, and on
board accesses to live raster signals or latch inputs. This includes
`$4212` blanking, board interrupt and HDMA deadlines, `$4201.7` edges,
`$2137` software latch, timed external beam latches, and reset. Catch
up for run targets, publication, and observation at a canonical cut
even without a port access, attached display or requested samples.
A side-effect-free debugger peek uses the materialized cut and never
executes a guest read. A guest read materializes its due phases
through the strobe, then samples its addressed port and performs the
specified read-clear, toggle, increment, buffer or open-bus action.

Autonomous work follows [PPU] §§1–8. Execute wrap and line latches,
VBlank transitions and OAM reload, force-blank/port contention gates
(including the CGRAM windows at clocks 88 and 1096), BG map/offset/
character slots at H=0–263, and the OBJ evaluate/compare slots at H=0–255.
Composition begins at H=23 with x=0 and x=1, runs through H=277
with palette, math and brightness, and retains each prepared sample.
Perform OBJ attribute work at H=270–337 and row-word fetches at H=272–339,
including time/range overflow and next-line handoff. Timed beam captures,
blanking and HDMA request timing remain observable even on lines with
no output. [PPU] §§1–2, 8, 10.

A write changes the next eligible consumer of the written value.
Fetched BG map words, effective vertical scroll, offset words and
individual plane pairs survive a later base or memory change. A
later plane slot can use a new base even within the same tile.
Live fine H scroll selects among fetched data. Evaluated OBJ
position/size and fetched row words survive, while a later
attribute read may see intervening writes. Preserve the staged VRAM
read word and port latch bytes. A new CGRAM value can affect an
uncomposed pixel using a prefetched index. Already composed codes
are fixed. Blanking, windows, CGRAM, brightness, Mode 7 arithmetic
and `SETINI` changes follow each consumer's own deadline.
[PPU] §§2–8.

At a cut retain the raster phase, active limits and latches, pending
beam capture, bus latches and addresses, memory holds, BG group/slot
and partial fetches, mosaic and affine continuation, both OBJ line
buffers and all partial selection/plane work, overflow flags and the
pixel/write cursor. Retain the previous raw main sample and its
eligibility for hires math, and any in-flight sample pair. The session
owns emitted codes and PCM. The cut retains their future-producing
continuation. Compare canonical state, ordered port/raster effects and
native A/V through irregular cuts between every class of dependency,
with sink attached and detached, then compare emitted bytes and
continuations after restore. A matching picture at field end alone
does not satisfy the gate. [PPU] §10, [ADR-0003], [ADR-0008] §§6–7.

After the APU composition lands, measure host instructions per
emulated second, including per-component cost, on the same fixtures,
effective settings and emulated intervals against Mesen2, ares, bsnes
and black-box snes9x. Report known reference clock and accuracy
differences with the measurements. The threshold is based on the
cheapest accuracy reference under those conditions. Play at ≤1.0×
proceeds. Above 1.0× through 1.5×, open a performance item and proceed.
Above 1.5×, require architecture review before the next cut. Reopen
the one-renderer decision only if repeatable measurements still place
Play above 1.5× after optimizing the common pipeline, profiling
attributes the excess to that pipeline, and an architecture review
accepts evidence that a second renderer can recover the budget. A
second renderer must pass the same state, ordered-effect, output,
irregular-cut and restore gates against Exact and meet the same
measurement criteria. [M-SNES epic #651], [#900].

### 3. Conservative S-CPU ↔ APU interconnect

Model two independent four-byte latch banks. On each operation below
bring both frontiers to the exact effect instant, drain work strictly
before it, then resolve equality by §1. Catch up to the **effect** time,
including DMA/HDMA phases and dummy reads that reach a real port.
The S-CPU port window mirrors `$2140–$2143` through `$217F`, indexed
by the low two bits.

| Operation | Exact dependency and effect |
| --- | --- |
| Main read | Apply due S-SMP output writes through the permitted tied phase, then return the committed SMP-to-CPU byte. |
| Main write | Resolve S-SMP progress and pending inbound changes first. Classify the exact write offset in the port window. In the first half, including its endpoint, update the CPU-to-SMP byte immediately. In the second half, stage the byte for the next window. |
| S-SMP read at `$F4–$F7` | Advance eligible main writes and staged commits to the designated sample phase. Return the committed CPU-to-SMP byte. A closing-window read samples before rollover's staged commit. |
| S-SMP write at `$F4–$F7` | Set the SMP-to-CPU byte at the actual S-SMP effect, also honoring permitted ARAM write-through. It can coexist with an opposite-direction write to the same port. |
| S-SMP write at `$F1`, bits 4/5 | Clear the corresponding pair of committed CPU-to-SMP bytes at the strobe. Keep the outbound bank. Keep delayed main strobes as ordered pending effects: a still-unmatured strobe may subsequently replace a clear. At a tie, apply rollover commits before a clear and a new main strobe after the clear. |
| System reset | Synchronize both sides. Power-on and warm reset clear both banks and cancel pending port writes. Restart the IPL and reinitialize the device phases per the [system rows] and [S-SMP] specs. |
| DMA/HDMA B-bus read or write | Use the main read/write rule at the actual permitted byte effect on the port or a mirror. Blocked bus phases produce no port effect. Preserve direction, channel and bus order. |

Use the [S-SMP] §4 Mesen2 baseline: the first half is through one
input clock in the two-input-clock port window (12 and 24 resonator
ticks from the window origin). Compare the true fraction even when a
main strobe falls between resonator edges. Use the actual S-SMP sample
edge, including wait states; retain the window origin, read phase,
staged bytes and their deadlines. The ordering for a tied clear and the
transient OR hazard on physical silicon remain provisional under
[U-1551]. Rev 1 models deterministic latch values. It does not synthesize
an analog glitch.

Shortcuts require an [ADR-0008] proof for each effect class and
direction. Establish the resource's actual observation and change sets
(including mirrors, clear/reset, shared memory, DMA and IRQ), witness
coverage, guaranteed lead and change floor, and bound the advance by
their effect horizons. Unknown or invalidated bounds use the conservative
path. Ordered effects are part of the proof: compare exact domain
coordinates, source, application ordinal, returned values and writes, as
well as canonical state at irregular cuts and after restore. Include
both sides of the half-window endpoint, ties, successive late writes,
both `$F1` pair clears, reset with an outstanding staged write and
DMA/HDMA through the mirrors. End-of-field digests alone miss several
of these races.

Apply the same contract to every later device sharing a resource or
signaling another master: SA-1, GSU, Cx4, NEC DSP/ST01x, ST018, MSU-1,
and later cartridge or expansion devices. Require explicit dependencies,
conservative scheduling first and a per-resource proof before lookahead.
A coprocessor clock or a host streaming worker supplies no implicit
permission to advance past a peer's possible effect.

### 4. S-DSP sequencer and ARAM

`top-sdsp` executes T0–T31, one step per 24 resonator ticks at the
chosen board rate and one signed stereo pair per 768 ticks, emitted at
T27. The two DSP ARAM slots and one SMP slot are on an 8-resonator-tick
bus grid. Run the due DSP reads and writes before the corresponding
S-SMP memory effect under the merged baseline. Keep collision subphases
as continuation state where a cut falls inside them. Use [S-DSP] §1's
ordered operations per step, including BRR reads and echo
read-modify-write traffic through the same physical ARAM. The finer
same-byte silicon collision is open in [U-1558]. `TEST` wait states and
`SLEEP`/`STOP` do not pause DSP cadence in the provisional baseline.
The SMP's own wait, timer and halt state remains explicit.

`$F2` latches the full 8-bit address. At the actual `$F3` SMP strobe,
reads select address `& $7F` and writes reach the DSP only with bit 7
clear. A due sequencer read or output latch precedes a tied SMP effect,
so the write feeds the next eligible consuming subphase. Keep external
registers distinct from sampled/internal values, including the
`ENVX`/`OUTX`/`ENDX` staging override. Honor writable-ARAM
write-through independently of DSP selection. DSP memory accesses
observe physical ARAM, including behind the SMP IPL overlay. [S-SMP]
§§2, 5, [S-DSP] §§1, 7–9.

Save both device clock phases, current step and subslot, pending ARAM
accesses, SMP wait/timer/proposal state and F2 latch, and the DSP
counter, every-other-sample flag, noise LFSR, register banks, all eight
BRR/interpolation/envelope/key-on continuations, source/directory/
BRR/pitch/ADSR/output and register staging latches, stereo
accumulators, and echo RAM cursor, FIR, ring and sampled parameters.
The common ARAM backing is saved once. Test a cut at each step, inside
shared-bus work, and between F2 and F3, then compare native pairs,
ordered effect bytes and future state after restore. A cut never
flushes a partial sample or waits for T0. [S-DSP] §§1.4, 12.

### 5. Field boundary and VID2

A physical field starts at `V=0, H=0` and runs to the next raster
wrap at `V=0, H=0`. Cold power-on begins Field 0 (`STAT78.7=0`) at
master edge zero, in forced blank. Field parity toggles on a natural
wrap, including in non-interlace. At the exclusive wrap cut, the
wrap/reset-latch work is still due at that edge. The first field's
metadata uses the power-on origin and Field 0. Warm reset can restart
the beam and parity as in the [system rows] spec without restarting
the absolute clock. Visible lines are 1–224 or 1–239. Line 0 primes
the pipeline. VBlank starts at 225 or 240 and lasts until line 0.
Latch overscan for blanking and the visible interval at the end of
line 0, and latch vertical interlace length at that same boundary.
A `$2133` strobe at equality follows the latch. Use live interlace
for the NTSC short-line predicate in Field 1 at V=240, as in the
[PPU] sampling split. Provisionally sample it at H=323, the first
affected dot. A write at that deadline leaves the current line's
length and dot map intact. The PAL long-line
baseline uses latched interlace timing and Field 1, with H=340
occupying clocks 1364–1367. Preserve per-consumer live effects of
`SETINI` on output and fetches as defined in the PPU. These
mid-field timing choices are provisional under [U-1520] and
[U-1586]. Overscan changes the aperture and VBlank edge, with the
steady field lengths below unaffected.

For stable timing, divide the master frequency by the actual
field length in clocks for one field, or use `2 × master Hz /
(Field0 clocks + Field1 clocks)` for the mean cadence. Pacing
consumes successive exact durations.

| Timing | Field 0 clocks | Field 1 clocks | Mean field rate (Hz) |
| --- | ---: | ---: | ---: |
| NTSC non-interlace, Field 1 short V=240 | 357,368 | 357,364 | 39,375,000/655,171 ≈ 60.098814 |
| NTSC interlace, 263/262 lines | 358,732 | 357,368 | 225,000/3,751 ≈ 59.984004 |
| PAL non-interlace, 312/312 lines | 425,568 | 425,568 | 322,445/6,448 ≈ 50.006979 |
| PAL interlace, 313/312 lines with Field 1 long V=311 | 426,932 | 425,572 | 3,546,895/71,042 ≈ 49.926733 |

Use ADR-0005's prediction convention (`frame_cut = 1`), with the
SNES edge defined at raster wrap. At the current cut predict the
first strictly later wrap if no registers change, using current
raster phase, pending/latch state and exact line lengths. Cap it at
one longest field plus one longest line from the current instant
(360,096 master clocks NTSC, 428,300 PAL, aligned downward to a
master edge if the current cut is APU-only), or the terminal bound
if sooner. Keep the predicted target across a debugger stop. Mid-field
retiming or reset can make the prediction miss the real wrap. Finish
the same half-open interval, flag it unaligned if it spans a reset,
an interior wrap or has a non-field endpoint, and predict anew from
there. Record the physical phase transitions and partial lines in
emission order. A physical wrap, HBlank change, VBlank and the CPU's
NMI flag and pin edges are distinct timestamps. Host pacing can follow
the exact master intervals and never supplies a guest deadline.
[ADR-0005] §2.1, [PPU] §1, [5A22] §5.

Publish VID2 from `SnesPpu` as ordered pixel-code spans, with master
line origin, raster coordinate, start, period, count and the
corresponding native codes. Preserve screen parity, interlace and
overscan metadata, blanking/sync, aperture and force-blank runs,
and the native order of changes in each line. Keep main-only
low-res output at native dot positions and separate true or
pseudo-hires sub/main positions in that order. Split spans where
sample spacing, blanking or resolution changes, including at a cut.
For VID2 revision 1, use H=23 as the provisional active sample
origin. The composition deadlines can prepare a code ahead of
emission, including x=1 at H=23. Emit position x at line clock
`92 + 4*x` for low-res and at `92 + 4*x` and `94 + 4*x` for a
sub/main pair. Stage prepared codes until their sample edges and
retain any unissued codes in the cut. In particular, a write
between preparation and emission cannot change a prepared code.
This phase is a digital output convention under [U-1521]. Preserve
the separate board HBlank signal according to the hardware schedule.
Canonical codes contain the hardware color/brightness information.
Hash stable output order and metadata independent of sink batching, splitting and
joining contiguous equivalent runs. The 512-wide buffer (duplicating
low-res dots), weaving and deinterlacing, cropping, and 8:7
pixel-aspect correction are presentation choices. They cannot change
native geometry or VID2. [PPU] §§7, 10, [ADR-0005] §§3, 5–6.

The session keeps the accepted A/V prefix and writer positions
immutable at run entry. Stage spans, PCM and effects from the
anchor onward and append the retained interval once, through
discovery/replay and across stops. Save the original prefix
alongside a session rewind anchor when needed. A mid-field File
restore without its matching prefix marks the first interval
incomplete and omits its canonical field digests. The machine
resumes from its cut, with future pixel and sample positions intact.
Never redraw old pixels from current RAM. [ADR-0013] §§1–3,
[ADR-0003] §10, [ADR-0005] §§5–6.

### 6. Canonical audio

The nominal rows, including the default `ntsc-3chip-213`, yield
32,000 Hz. The named warm-resonator rows yield 32,040 Hz. The latter
is the APU specs' recommended rate, with board selection governed
by [system rows] and D4. The S-DSP's native Gaussian path, digital
mute and raw stereo pairs remain in the APU domain. `top-audio`
projects this input onto the power-on 48 kHz grid of [ADR-0005] §4.

| Native rate | GCD with 48 kHz | Native pairs per 48 kHz interval | APU ticks per interval | DSP steps per interval |
| --- | ---: | ---: | ---: | ---: |
| 32,000 | 16,000 | 2/3 | 512 | 64/3 |
| 32,040 | 120 | 267/400 | 12,816/25 | 534/25 |

At grid boundary `n`, the native-clock phase from the common
origin is `n × num/den` using the reduced pairs-per-interval ratio.
Advance the integer index and remainder by adding `num` and carrying
at `den`. This is the native **clock** phase. The held signal changes
at actual T27 emission times, including after a reset that rephases
the sequencer. The audio grid is a derived publication deadline,
without a third scheduler domain or a required clock edge in either
domain. Compare the rational boundary `n/48,000` to a cut by
cross-products. Bound `n` by the live horizon, use `u128` for absolute
products, and use only bounded interval differences as weights.

Choose exact area integration of held native samples for projection
revision 1 ([U-1559]). Index `i` integrates over
`[i/48,000, (i+1)/48,000)` and is emitted at the closing boundary.
The initial hold is silence. Within each interval measure overlap
in units of `1/Qa` APU ticks, where `Pa/Qa` is the reduced
APU ticks per output interval in the table. Sum signed stereo
`value × overlap` in wide integers, divide by `Pa` (truncate
toward zero), and saturate once to i16. At equality the just-closed
interval uses the previous hold and the new native sample starts
the next interval. Publication is exclusive at the cut, so an
output closing exactly at a cut belongs to the suffix. This causal
kernel has bounded state and unity DC gain, with the box response
and its imaging as a deliberate initial digital-projection
tradeoff. A different kernel requires a new projection identity
and measured cost, output response and continuation fixtures.

Retain the grid index, phase remainder, held pair, partial stereo
areas and last integrated cursor. At a cut between audio boundaries
or native transitions the remaining constant-level tail is implicit
in the held pair and cursor. Warm reset preserves the output grid
and pre-reset area and applies the new hold as a timed source change
where the chip requires it. Test phase carry, impulse, constant
level, signed rounding, equality, warm reset, and long split and
restored output for both rates. Host EQ and monitor mutes are
presentation. MSU-1 mixing is deferred to [#932] and shares the
same canonical grid and final saturation under the FXPAK profile
([cartridge bus] §§4–8).

### 7. Firmware, board rows and claims

Resolve the S-SMP boot role before construction. Stock IPL identity
is the 64-byte `snes-smp-ipl` from the [firmware inventory], with
SHA-256 `c95f88b299030d5afa55b1031e2b5ef2dff650c4b4e6bb6f8b1359436521278f`
and SHA-1 `97e352553e94242ae823547cd853eecda55c20f0` as catalogue
evidence. An explicit stock request with absent or mismatched bytes
fails with a typed diagnostic. The independently authored open IPL
is the ordinary-play default and has a distinct boot kind and exact
SHA-256 of the assembled 64 bytes. [#887] must pin and verify that
digest alongside the versioned artifact before the default ships.
Phase 1 provides no open-IPL digest. Each image boots through its
own vector, has verbatim readback while mapped and supports the
RAM write-through and overlay controls in [S-SMP] §5.

Keep open IPL ineligible for Hardcore, Ranked and Verify. Qualification
requires an explicit ADR change naming the exact digest and evidence:
64-byte overlay and correct reset vector, `SP=$EF` and cleared init
range, preserved `CONTROL.7` and disabled timers, the stock ready
window and `AA/BB` handshake, zero-block and arbitrary-nonzero commands,
cross-page and multiblock upload including termination deltas,
direct zero-page/I/O upload, and warm restart. Compare exact ordered
port traces and continuation at irregular cuts in both clock
profiles. Document detectable mapped-byte differences, internal
entry points and per-byte timing differences ([U-1555]), and
qualify only a claim that explicitly accepts the distinct boot
identity and its proven scope. Stock identity by itself grants no
claim. [S-SMP] §5.3, [ADR-0005] §10.

For later LLE coprocessors, verify the part and each required role's
canonical extent and digest. DSP-1/1A/1B/2/3/4 use 6 KiB program and
2 KiB data roles, ST010/011 use 48 KiB program and 4 KiB data, Cx4
uses its 3 KiB data ROM, and ST018 uses 128 KiB program and 32 KiB
data. Use the [firmware inventory] for verified component identities,
including explicit verified recipes for splitting any combined dump.
A PRG match can identify a board candidate. DSP revision selection
also needs PCB or component evidence. Missing, mismatched and
ambiguous firmware roles produce typed errors without HLE fallback.
No copyrighted firmware, ROM, BIOS, XBAND media, logo, art or dump
belongs in the repository. [cartridge resolution] §§5–9,
[M-SNES epic #651] D6, D10.

The ten rows in §1 are the evidenced configurations. The default
`ntsc-3chip-213` is CPU/PPU1/PPU2 2/1/3, NTSC and nominal APU,
with expansion present. Select CPU and PPU quirks by row, including
distinguishing one-chip boards that report the same revision nibbles.
NTSC-J/U is region metadata on the same timing. The APU clock is part
of the board configuration. Claim admission may match exact supported
board rows and installed firmware without treating the warm APU row
as an overclock. Refuse free-form clocks and silicon matrices.
[system rows], [ADR-0005] §8.

MSU-1 is an authentic cartridge device under the selected FXPAK ABI
revision 2, with `$2000–$2007` registers, separate seek and track
commits, and exact 44.1 kHz PCM track edges. Its immutable manifest
binds the resolved data object `<stem>.msu` and each requested
`<stem>-<n>.pcm` by role, digest and extent. Start with deterministic
immediate readiness per the merged spec. Establish the guest ABI
and fixture semantics before adding a streaming worker. Host stalls
or failed reads are dealt with outside guest time. They never alter
guest busy, interrupts, clocks, stream position or sample time. Any
later guest busy duration requires an evidenced emulated deadline
and versioned profile. [cartridge bus] §§4–8, [#932], [ADR-0005].

`top-session` enforces the single ADR-0005 integrity gate on all
frontends from a qualified cold-boot epoch. Hardware configurations
need explicit admission and matching identities. Presentation may
change independently of canonical streams. Future overclock,
no-sprite-limit and other guest-altering enhancements are refused
in all three claims, as are cheats, mutable inspection and
unqualified firmware or device profiles. Register any approved
ordinary-play hack in the [hacks registry]. The ADR allocates no
hack. Clock origins, buffers and reset state have no dependency
on host wall time, OS randomness or worker scheduling.

### 8. Content identity, state and continuation gates

Resolve recognized copier headers and interleave from verified
formats, or require an explicit layout. Select the board from
explicit choice, then manifest, verified hash, then header
heuristic, in that order. Ambiguity yields a typed diagnostic.
Validate patch representation explicitly, via a verified manifest
or user choice. Never retry IPS with an automatic ±512 shift.
Record separate SHA-256 digests for the source import bytes,
normalized unpatched base, versioned ordered patch chain (including
format, direction and representation), and normalized final PRG.
ExLoROM is excluded from Milestone 1. The battery-save key is a
separate durable-layout-qualified namespace, with compatible
explicit save associations for sharing. A rejected launch or import
cannot mutate durable bytes. [cartridge resolution] §§1–7.

Machine identity binds the family/composition, named board and
resolved regional configuration, exact clocks and phase contract,
revisions of the tie policy, field convention and audio projection,
controller wiring and resolved guest options, deterministic power-on
policy/seed, the four media digests, cartridge/slot wiring and
manifest roles, firmware kinds and digests, and admitted hacks.
Replay and netplay also bind initial durable bytes and the input
contract. Save physical RAM and pending grants, bus and interrupt
latches, PPU and APU pipelines, mapper/controller continuation,
partial audio and the canonical cut. Presentation transforms and
already emitted output stay in the host, as do observer history,
read-ahead caches, file handles and integrity authority.
[ADR-0003], [ADR-0005] §§4, 10, [ADR-0013].

Validate identity, schema, cut/domain, chunk extents, scalars and
cross-device invariants before committing any load. A mismatch
leaves machine, sinks and durable state unchanged. Slot and
Positional loads must match the live composition. File may rebind
verified media from the same identities before atomically installing
the image. Use append-only chunk versions or a behavior epoch
change as appropriate, updating [schema registry] and
[standalone identity tests] whenever an identity changes. A
migration missing a necessary history cannot claim exact
continuation. Cold power-on uses defined register values and zeroing
or an explicit recorded seed for undefined bytes. Warm reset
preserves the specified RAM, persistent bytes and absolute time.

For each cut below, add continuation fixtures for the devices it
introduces. Run uninterrupted and with irregular split, Slot,
Positional and File restores as the formats become available.
Compare canonical state, ordered effects and the emitted streams
from each cut through resume. Include save-before/pending,
save-after/applied and wrong-identity rejection. Digest equality is
an efficient summary once byte/state/ordering checks have
established the contract.

## Cross-spec reconciliation

| Source difference | Implementation disposition |
| --- | --- |
| [CPU] §8 prose vs. public structs | Align the prose and pin mapping in [#871] with `m_flag`/`x_flag` and the actual `InterruptLines` fields (`nmi`, `irq`, `irq_lock`, `abort`). Board edge receipts and reset remain explicit composition concerns. Check that the bus-cycle fixture observes the intended pins. |
| PAL exceptional line | Field 1 means `STAT78.7=1`, the odd interlace field in [5A22]/[U-1511] terminology and [system rows]. The [PPU] mapping places the 1,368-clock V=311 there, in the 312-line field. Align the labels in the implementation cuts. Its exact dot stretch remains provisional under [U-1520]/[U-1586]. |
| HDMA scanline limit | The [5A22] HDMA numeric example counts from V=0, while its blanking examples use V=225/240 as the first blanked line. Use the [PPU] §2 schedule provisionally: V=0 through the last visible line, with no request on the first VBlank line. Pin both end cases in [#878] and reconcile the numeric examples there. |
| Multitap while OUT0 is high | Under [U-1590], follow Mesen2 provisionally. Clock the selected sub-port pair during the read and return the multitap ID bits `10` while the strobe remains high. Preserve the shared OUT0 latch and IOBit routing. |
| DSP under `TEST`, `SLEEP` and `STOP` | The continuing 24-tick cadence is provisional `single-source (ares)` in these cases. Track clock independence, glitches and SMP timer behavior separately in [U-1552]/[U-1553]. |
| DSP-1 and DSP-1A | [U-1574] asks for canonical split-role identities. The merged [firmware inventory] (#744) records identical program and data mask-ROM digests for DSP-1 and DSP-1A. Use those shared bytes and preserve any independently resolved revision/wiring identity. Equal firmware cannot distinguish the two labels. |

## Ordered Milestone 1 implementation cuts

| Order | Cut and acceptance |
| --- | --- |
| 1 | [#871] W65C816 pin/cycle continuation and pinned SingleStepTests vectors. |
| 2 | [#873] SPC700 resumable cycle engine, vectors, timers and I/O phase fixtures. The two CPU cuts can proceed independently. |
| 3 | [#876] Both domains, board, cartridge bus, general DMA, counters-only PPU and debugger bring-up. Prove exact APU-only and shared-edge stops with restore. |
| 4 | [#878] Full DMA/HDMA arbitration and a timed raster witness. Preserve the originating channel and order across a split or restore. |
| 5 | [#880] Modes 0–1, sprites and palette. Apply the raster witness through the shared catch-up pipeline. |
| 6 | [#882] Modes 2–7, windows, math, mosaic, hires, interlace and VID2. Verify variable spans, physical field accounting and partial output. |
| 7 | [#885] Interleaved S-DSP, ARAM collisions, F2/F3 and step-level continuation. The DSP can land independently of the remaining video work. |
| 8 | [#887] Port interconnect, IPL resolution, native DSP and canonical PCM. Exercise cross-domain effects at irregular cuts and the two sample rates. |
| 9 | [#892] Session state, SRAM, rewind, run-ahead, movies, netplay and claim gates. Verify prefix restoration and atomic identity mismatch. |
| 10 | [#896] Desktop integration, library, firmware panel, input and OBS. Gate the owner demo on LoROM and HiROM with sound, reopened SRAM, save round trip, rewind and the same HDMA effect in Play and Exact. |
| 11 | [#900] Publish the comparable cost measurements and apply the performance thresholds after the APU is available. |

## Cross-family review (2026-12-24)

The record was read against `main` and against the family records that
came after it. Nothing in the decision changes. Five notes bring its
wording up to date.

1. The reservations of §1 are the values on `main` and are final:
   `DomainId::SnesMaster = 10` and `SnesApu = 11`, `SourceId::SnesPpu = 10`
   and `SnesApu = 11`, `GuestCpu::W65C816 = 6` and `Spc700 = 7`. Where §1
   calls them provisional or asks for a recheck at [#876], that is history.
2. The hardware units moved out of `top-core` into `top-snes` after this
   record was written. The composition type is still
   `top_core::snes::Snes`. The links at the end of this file already point
   at the new places.
3. Two independent oscillators with no shared grid, one domain-tagged cut
   and shared edges normalised to the master (§1) is the model for a later
   family of the same shape. A family may take one common grid instead
   when its run horizon is acceptable, and then it states that horizon and
   tests it, as the PlayStation record (ADR-0053) does. It never rounds
   one oscillator to the other.
4. §5 keeps weaving, deinterlacing, the 512-wide buffer and aspect
   correction as presentation. [ADR-0063] now puts the deinterlacer and
   the `interlace` option in one shared place for every family. The field
   convention, the span stream and its digest in §5 are not changed by it.
5. The same-instant order of §1 is revision 1 and the audio projection of
   §6 is revision 1. A change to either is a new revision in the machine
   identity (§8), never an edit in place.

## Consequences

The exact domain encoding avoids both oscillator drift from rounding
and the short lifetime of a single common grid. It makes cross-domain
port effects and debugger stops first-class compatibility contracts.
The renderer and APU optimizations can advance only as far as
their proven dependencies allow. The Phase 1 unknowns remain
visible through the provisional choices above, and changes to
canonical ordering or projection require a versioned decision.

[ADR-0002]: 0002-timebase-and-scheduling.md
[ADR-0003]: 0003-state-model.md
[ADR-0004]: 0004-cpu-core-form.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0008]: 0008-effect-lookahead.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[ADR-0063]: 0063-video-frame-contract-views-interlace-rasters.md
[SMS/GG]: 0015-sms-gg-family.md
[Neo Geo CD]: 0016-neo-geo-cd-family.md
[Game Boy]: 0025-game-boy-family.md
[3DO]: 0026-3do-family.md
[Atari Lynx]: 0027-atari-lynx-family.md
[CPU]: ../../crates/top-w65c816/src/lib.rs
[5A22]: ../../crates/top-snes/src/board.rs
[PPU]: ../../crates/top-sppu/src/lib.rs
[S-SMP]: ../../crates/top-spc700/src/lib.rs
[S-DSP]: ../../crates/top-sdsp/src/lib.rs
[cartridge resolution]: ../../crates/top-cart/src/snes/mod.rs
[cartridge bus]: ../../crates/top-snes/src/cart.rs
[system rows]: ../../crates/top-snes/src/sys.rs
[Domain tags]: ../../crates/top-time/src/lib.rs
[AV tags]: ../../crates/top-bus/src/av.rs
[guest CPU types]: ../../crates/top-bus/src/guest.rs
[snapshot cut wire]: ../../crates/top-state/src/snapshot.rs
[firmware inventory]: ../../corpus/firmware/snes-inventory.toml
[Mesen2 oracle recipe]: ../tools/SNES-MESEN-ORACLE.md
[clean-room policy]: ../process/CLEAN-ROOM.md
[hacks registry]: ../process/HACKS.md
[schema registry]: ../../schemas/
[standalone identity tests]: ../../crates/top-core/tests/standalone_ids.rs
[U-1511]: ../unknowns/U-1511-snes-5a22-hvbjoy-hblank-and-pal-1368-line.md
[U-1520]: ../unknowns/U-1520-sppu-raster-counter.md
[U-1521]: ../unknowns/U-1521-sppu-pipeline-edges.md
[U-1551]: ../unknowns/U-1551-snes-smp-cpu-port-same-edge-race-and-latch-window.md
[U-1552]: ../unknowns/U-1552-snes-smp-test-register-ram-disable-and-wait-glitch.md
[U-1553]: ../unknowns/U-1553-snes-smp-opcode-bus-cycle-divergences.md
[U-1555]: ../unknowns/U-1555-snes-smp-open-ipl-readback-and-entry-points.md
[U-1558]: ../unknowns/U-1558-snes-sdsp-mid-sample-smp-aram-phase-tiebreak.md
[U-1559]: ../unknowns/U-1559-snes-sdsp-canonical-resampling-kernel-choice.md
[U-1574]: ../unknowns/U-1574-dsp1a-firmware-roles.md
[U-1585]: ../unknowns/U-1585-snes-master-and-apu-clock-tolerances.md
[U-1586]: ../unknowns/U-1586-snes-pal-board-revisions-and-long-scanline.md
[U-1590]: ../unknowns/U-1590-snes-multitap-strobe-high-and-subport-clocking.md
[M-SNES epic #651]: https://github.com/Tower-of-Power/topemu/issues/651
[#869]: https://github.com/Tower-of-Power/topemu/issues/869
[#871]: https://github.com/Tower-of-Power/topemu/issues/871
[#873]: https://github.com/Tower-of-Power/topemu/issues/873
[#876]: https://github.com/Tower-of-Power/topemu/issues/876
[#878]: https://github.com/Tower-of-Power/topemu/issues/878
[#880]: https://github.com/Tower-of-Power/topemu/issues/880
[#882]: https://github.com/Tower-of-Power/topemu/issues/882
[#885]: https://github.com/Tower-of-Power/topemu/issues/885
[#887]: https://github.com/Tower-of-Power/topemu/issues/887
[#892]: https://github.com/Tower-of-Power/topemu/issues/892
[#896]: https://github.com/Tower-of-Power/topemu/issues/896
[#900]: https://github.com/Tower-of-Power/topemu/issues/900
[#932]: https://github.com/Tower-of-Power/topemu/issues/932
