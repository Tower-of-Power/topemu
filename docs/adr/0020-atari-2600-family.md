<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0020 — Atari 2600 as a native family

- Status: accepted
- Date: 2026-12-17
- Accepted 2026-12-17 by the orchestrator under the owner's delegation, after an opus-5.5 review.
- Inputs: [#366 and discussion](https://github.com/Tower-of-Power/topemu/issues/366), [M-A26 r2, D1–D14](https://plans.paulo.dev/p/m-a26-atari-2600-bb8cffbe), [ADR-0015](0015-sms-gg-family.md), [ADR-0016](0016-neo-geo-cd-family.md), [ADR-0019](0019-neo-geo-pocket-family.md)

## Context

The 6507 can move an object with a write, switch banks with a discarded
read and end a picture in the middle of a line. No vertical counter tells
us when that last write will happen. We need one bus timeline that can
stop before the first pixel of the next field, even when the program
never supplies a usable sync pulse.

Hardware evidence and confidence stay in the [CPU], [TIA], [RIOT],
[cartridge] and [I/O] headers and the [U-1400–1459 range][unknowns].
The policies below resolve integration choices. Follow [clean room][clean]
and compare pinned revisions with all developer options recorded. Use
Stella on divergence, cross-check with Gopher2600 and MAME, and use MAME
and tape documentation for real Supercharger loading. Use NMOS decimal
SingleStepTests plus dedicated RDY vectors, with transistor evidence for
unstable opcodes. Keep vector ingestion in `top-vectors`.

## Decision

### Composition and clocks

Build `System<A2600>` in `top_core::a2600`. The board owns bus decode,
input wiring, cartridge, clock phases and the frame detector. Use the
shared `top-6502` NMOS 6507 profile (decimal enabled, no IRQ, NMI or SO),
`top-tia` for picture, audio and input pins, and `top-riot` for 6532
RAM, ports and timer. Keep mapper modules in `top_a2600::cart`, which
`top_core::a2600::cart` re-exports. Keep chip
crates under the architecture lint, free of host formats and I/O.

The [top-a2600] crate is the family crate. It owns the [controller and jack models][I/O], the right-jack
[24LC256 EEPROM][eeprom] (`SaveKey` and `AtariVox`) and the [cartridge
logic][cartridge]: the bus trait, every mapper scheme (tier 1 and tier 2,
the 3E family, DPC, the ARM carts DPC+/CDF/CDFJ and the Supercharger with its
tape), the three backing-space numbers and the unit tests that drive a
mapper or the EEPROM directly. Run `cargo test -p top-a2600 --lib` to
exercise them independently. The I/O models use the TIA colour-clock and line periods from `top-tia`.
`top_core::a2600` keeps `System<A2600>`, the scheduler, the state adapters
and the debugger, and re-exports the moved items through its own `eeprom`
and `cart` modules. The write-cycle length depends on `Config` and
`CPU_TICKS`, which stay in `top-core`: the crate takes the cycle count as an
argument. The crate must stay independent of `top-core`, `top-content`,
`top-session` and every sibling family. State identity is unchanged by the
move: the EEPROM serial keeps instance path `[7,0,0,0]` and its image keeps
block key 1, and every mapper keeps its `MemId` paths and `Pod` layouts.

Use a static [Composition] with a local resource table, 6507 at rank
zero, initially identical Fast and Exact ordering. Keep the default
`REFERENCE_DOMAIN = DomainId::Md` and `reference_bounds`. Accept ordered
Md endpoints only, including equal endpoints as an empty run. Reject
foreign domains, reversed bounds and incompatible profiles before
mutation. Use checked absolute u64 edges. Cold tick zero starts h=0,
CPU phase zero and PCM index zero. One colour clock (CC) takes 45 local
ticks, a CPU/RIOT cycle 135 and a normal line 228 CC or 10,260 ticks.
Assert that every h=0 starts on a CPU-cycle boundary (tick modulo
135 is zero), including after RSYNC, during WSYNC and after restore.

| Console | Local Md ticks/s (H) | Scheduled CC/s | Nominal lines |
|---|---:|---:|---:|
| NTSC | 161,079,525 | 3,579,545 | 262 |
| PAL | 159,610,272 | 53,203,424 / 15 | 312 |
| SECAM | 160,312,500 | 3,562,500 | 312 |

NTSC is exact against the tabulated clock. PAL's 45 ticks are a
**scheduling approximation** to 3,546,894 Hz, about 0.84 tick per
312-line frame. The separate PAL and SECAM video oscillators (4,433,618
and 4,453,125 Hz) concern colour encoding only ([I/O] §13).

SECAM divides neither Sega master. Choose a **board-local Md epoch**
as for PAL SC-3000 in ADR-0015. ADR-0019's `DomainId::Ngp = 4` stays
untouched. Set H to 45 × 3,562,500 so the frozen
[CPU] §2 constant grant cost holds without jitter or a new wire tag.
Carry the selected rate through every deadline, observation, state,
audio conversion and host time mapping. A PAL boolean is insufficient.
Test 23,712 CPU cycles per 312 normal lines at 1,187,500 Hz (50.0801
fields/s). PAL-60, SECAM-60 and NTSC-50 change layout, never H.

For a device at p/q Hz, start with residue zero. Over d elapsed ticks
divide `residue + d × p` by `H × q` using checked wide integers. Deliver
the quotient of edges and retain the remainder. The next edge is due
after `ceil((H × q − residue) / p)` ticks. Dispatch a due edge only
inside the exclusive horizon, saving a due-but-unconsumed edge at the
bound. Split batches before interactions. Apply this to DPC's 20,000 Hz
profile (U-1438), playing tape at its sample rate (44,100 Hz fixture)
and later ARM7 at 70 MHz including wait states. Account for ARM work
on the same timeline as 6507 work. Never round per access or field.
Verify counts, phase and next edge over a second and irregular splits
on each profile. No floating point, host clock or thread timing in core.

### One bus cycle and its ties

Keep the frozen [CPU] §§1–2, 8–10 interface. Retain the logical 16-bit
address and present `address & $1FFF` on every transfer. At grant g
install the receipt immediately and charge the start once. Process CC
starts g, g+45 and g+90. **Strobe at e = g+134**, the last tick of
the third CC. Capture the byte or commit the write once. The first CC
affected by a TIA write is **t = e+1 = g+135**. Complete the cycle at
t with the saved result, even if a cut intervenes. Thus cycle 1 affects
h=3 and cycle 76 affects the next h=0. This placement within the last
CC is board policy ([TIA] §2).

At any instant settle the following due phases in order. A cut at the
instant leaves all of them pending.

1. Account for prior audio up to the edge. Apply timestamped host changes
   in acceptance order, including asynchronous trigger latching. Advance
   due independent cartridge clocks before sampling their outputs.
2. On a CC start apply immediate TIA strobes, then latency-queue entries
   in issue order. Use [TIA] §2 delays from t, including VBLANK video
   +1, HMxx/HMCLR +2 and HMOVE +6. Compare motion before delivering
   pulses, clock objects, resolve colour and sample collisions, then
   advance h. CXCLR precedes the sample, so an overlap can set the bit
   again. A read at e misses that hit. AUDV contributes from t. Integrate
   instantaneous channel levels **before** any same-CC audio phase event.
   Preserve the independent 228-CC audio phase through RSYNC.
3. At each cycle's last tick, even during a wait, advance RIOT through
   that tick and update PA7 once before access ([RIOT] §§5–11). Resolve
   a granted transfer as below. Capture reads before read-to-clear.
   INTIM on underflow sees $FF and leaves free run and flag set. A
   reload on wrap replaces the count but keeps the flag. Apply the same
   protection on each re-wrap.
4. At a cycle boundary finish the previous grant, then arbitrate the
   pending proposal with the settled WSYNC level. A low RDY withholds
   only a read. Keep its identity and phase with no charge, transfer or
   repeated device callbacks. Writes proceed, including both writes of
   INC WSYNC. Release at wrap, with zero wait for WSYNC at h=0. The
   resumed read occupies h=0..2. Board clocks continue throughout.

The cartridge observes **every actual cycle** at e, including reset,
JAM, stack, dummies, RMW and A12 low. Supply physical address, direction,
kind and resolved data. Direction and kind are model metadata. There
is no R/W or select pin on the connector. Split observation into address
decode and data resolution within one transaction ([cartridge] §§1–14).

- On A12 low, A7 low selects TIA, A7 high selects RIOT (A9 low RAM,
  high I/O). Complete that access even when a snooper switches banks.
  On A12 high only a read can take cartridge data. The CPU drives writes.
- Apply same-access address hotspots before fetching the mapped byte.
  Respect each mapper's explicit exceptions. FE consumes the cycle
  following $01FE using the old mapping, then selects from resolved D5.
  AR $1FF8 reads the old window before control commit. Deliver data
  snoops once, including 3F dummy writes. Reading a split RAM write
  port stores **and returns** the current open-bus byte. Writing the
  read port leaves RAM alone.
- Latch the resolved byte after each transfer, including writes. Refine
  D10 per [TIA] §9. All sixteen TIA read offsets drive **$C0**, with
  unused upper bits zero. Retain D5–D0 from the preceding bus byte.
  After $FF, $0E returns $3F and released INPT4 returns $BF. Developer
  randomisation substitutes seeded bits **only on D5–D0**. A debug
  peek advances neither bus history, seed stream nor device state.

For **each** tie below require exclusive stops at t−1, t and t+1 Md
ticks around the named edge, also bracketing the originating e and
grant/completion. Sweep the stimulus across adjacent legal CC or CPU
phases. Compare ordered traces, bytes, next stop, state and joined
A/V digests for straight, split, restored and armed runs.

| Edge under test | Distinguishing observation |
|---|---|
| CPU strobe / RESPx / object clock | Old final pixel, reset before next object tick, including h=0 |
| WSYNC / wrap | Zero wait, held read, consecutive RMW writes and one release |
| HMOVE / HMxx / counter | Delayed start aligned with a pulse, equality suppresses delivery |
| Collision / CXCLR / read | Clear and re-latch, delayed VBLANK inhibition and pre-hit read |
| RIOT timer / access | INTIM $00, $FF, $FE across wrap, TIMINT and reload flag protection |
| Hotspot / data | Same-read F8, next-cycle FE, A12-low snoop and dummy write-port read |
| AUDV / audio closure | New level counted before shift, including [TIA] §10's CC 94 → 149 average of 7 |

### Amendment to ADR-0005 §2.1

For a software-timed raster with this detector, replace prediction and
the single preselected field target in [ADR-0005] §2.1 rules 1–3 with
**first detected boundary**. Keep half-open intervals, exclusive cuts,
split lines and host independence. Record the integer `frame_cut = 2`
for A2600 only in movies and the netplay handshake ([ADR-0005] §10.5).
Reject a mismatch. Predicted fields keep `frame_cut = 1`.

**Detector.** Start low and unarmed at power-on. On a VSYNC D1 rise arm
and zero the count of high colour clocks, which stops at 228. An
unchanged level does nothing. A fall below 228 cancels the pulse. At 228,
one whole line at any phase, cut on the **fall itself**, even mid-line.
VBLANK does not gate qualification ([TIA] §3, [I/O] §14, U-1411).

A fall before the 20th horizontal wrap after a qualified cut does not cut. The first
pulse started the vertical retrace of the receiver, and a second one
cannot start another field there. A forced cut starts no retrace.

The first version of this rule asked for two horizontal wraps, as Stella
does, and for no frame age. A survey of eight fields of 536 cartridges
on 2027-01-01 changed both. RealSports Volleyball and StarMaster hold VSYNC for 252 and
234 CC, and rolled. Pick 'n' Pile sends a second pulse four lines after
the first, and gave an empty field after each picture. No other pulse in
the set is shorter than two lines.

The field of the state that held the wraps (0 to 2) now holds 3 plus the
clocks. A state from before this rule keeps its meaning, and the field that
it was in still ends.

Count all wraps since the last cut independently. At **675 wraps** force
a marked cut unconditionally. This replaces the interim conditional
51-count timeout with one bound (624 + 51) even for repeated short
pulses, missing or stuck sync. Count the outgoing CC's wrap under the
old VSYNC level before evaluating a write effective at the new CC.
A qualifying fall at the ceiling wins once. Reset field age and pulse
qualification at either cut. A held high across a forced cut must fall
and rise again to rearm. Preserve the real pin, beam, pending writes,
object and audio state. Never synthesize a sync write. Set `aligned`
only for two consecutive qualified endpoints. A forced interval with
all output captured is complete even if unaligned.

**Execution.** Implement an A2600-specific bounded frame entry alongside
ordinary exact-target runs. Both advance the same detector, including
when capture is off. [ADR-0005] §14 rejects discovering a cut after
`Play` has passed it. Here the outgoing CC establishes the wrap and
the bus strobe fixes the falling write at e. The board knows the
decision **before** the exclusive cut T = e+1. A wrap
without a transfer uses the same next-CC boundary. Record the decision
in the outgoing cycle, leaving the TIA effect, cycle finish, new input
and first pixel at T pending. Keep the detector's boundary sequence,
time and reason in the continuation so a return or restore at T cannot
rediscover it. Drain all work strictly before T and commit receipts,
output and `system.cut()` at the **actual** endpoint. Do not return early
through a generic `run_until` that installs its original target. No
debug probe, sentinel fault, rollback search or extra scheduler
instantiation is needed for normal frame completion.

[`Execution::stop_device`](../../crates/top-core/src/exec.rs#L1581)
already lowers `stop_at` in Play while recording a render error. Give
the bounded entry the same minimum-horizon operation with a separate
normal completion reason. A detected field never sets `device_stop`
or returns `DeviceStopped` on its own.

Signature sketch for `System<A2600>` (the workspace lends the recovery
and equality slots and pass-local sinks of [ADR-0013] §1).

```rust
enum FieldEnd { QualifiedFall, Forced675 }

struct FrameRun<R> {
    outcome: RunOutcome<R>,
    end: Option<FieldEnd>,
}

fn run_frame_bounded(
    &mut self, exec: &mut Play, horizon: Time, workspace: &mut FrameWorkspace<'_>,
) -> FrameRun<Infallible>;

fn run_frame_stoppable<O, R>(
    &mut self, exec: &mut Inspect<O>, horizon: Time, workspace: &mut FrameWorkspace<'_>,
) -> FrameRun<R>
where O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind;
```

| Retained result | `outcome` | `end` |
|---|---|---|
| Horizon before detection, including an empty run | `Reached(horizon)` | `None` |
| Detector first or exactly at horizon in Play | `Reached(T)` | `Some(QualifiedFall)` or `Some(Forced675)` |
| Armed watch before the boundary | `Stopped` at the watch cut | `None` |
| Frame step or an armed watch tied with detection | `Stopped` at T with `StopSite::FieldEnd` and every tied watch | Same detected reason as Play |

Use the ordinary reached result for an observed run with no matching
stop or step. The session supplies the field-end timing rule for a
tied stop. Report it once, already consumed, with no resume waiver.
Preserve ADR-0013 fault precedence and tied reasons. Only a retained
completed field carries `end`, never discarded discovery or an error
that restores the entry state.

A caller's earlier horizon returns a prefix and leaves the detector
live. Equality reports the completed field once. An empty run emits
nothing. Arbitrary time runs can cross boundaries and must reproduce
the same boundary stream. Frame step in [ADR-0013] §4 follows the
current detector until completion, including after a breakpoint. Line
step stops before the next distinct h=0, independently of WSYNC.

**Storage.** Implement `CoreSession` on a dedicated `A2600Session`.
`NativeSession`'s predicted field and fixed capture assumptions do not
apply. CPU writes start on three-CC boundaries and RSYNC forces h=225
with three CC left. It cannot extend a line under this phase policy.
Thus 675 wraps take at most 153,900 CC or 6,925,500 ticks. Use this
checked upper horizon from field start, never restart it on resume.
Preallocate for 676 line fragments (including split ends), 153,900
codes and up to one span per code before coalescing. At the slowest H,
`ceil(6,925,500 × 48,000 / 159,610,272) = 2,083` stereo pairs suffice
for any starting sample phase. Reserve equivalent room for retained
and provisional output. Reject invariant violations without truncating.

**Stops and replay.** For field start F and command entry S, retain
`[F,S)` with its exact span cursor and sample indices. Lend recovery
slots at S and for the equality check. Stage output, effects and
observer journals separately. Take the earliest of detector, horizon,
fault and probe cuts, including all eligible ties per [ADR-0013] §§1–3.
Post-effect at e requests e+1, so a VSYNC watch can tie the cut. Check
equality on disposable state when due. Restore S and journal marks and
rerun exclusively if discovery went too far. Append `[S,T)` once, finalize
a tied field once, and waive only pending occurrences on resume.
A mid-field external load without its prefix marks the first field
incomplete and omits its digests.

Given identical state and ordered timestamped events, each next phase,
including detection, is a function of that prefix. No phase at T can
affect the decision already made before T. Concatenating runs at any S
therefore gives identical cuts, samples and effects by induction.
Rewind restores a cut slot and replays its event suffix. Run-ahead uses
private slots and discards speculative effects. Movies record the seed,
identity, cut convention and tick-ordered inputs, including transport.
Netplay agrees those inputs and initial durable bytes, predicts only
inputs, and rolls back from the last common anchor on correction.
Recompute **all** later cuts and input assignments from there, since
a corrected input can change VSYNC. Bind frame-relative input to the
recomputed opening cut and preserve explicitly tick-stamped input.
Compare only confirmed hashes and publish durable effects once by
(time, source, ordinal). A nominal frame count never reconstructs time.

Test a fall after exactly one line, a fall one cycle early, a second
pulse inside and after the retrace, a mid-line cut, sync stuck high across two ceilings and a qualified fall
at wrap 675. Split inside the pulse, across a PCM closure and between
e and cycle completion. Tie a watch and frame step at the same cut.
Replay with corrected input moving the fall by one line. Require the
same confirmed state, cuts, VID2, AUD1 and persistence as a straight
run with corrected input from the start.

### Output and pacing

Emit progressive `SourceId::Tia` spans with seven-bit colour/luminance
codes and blank flags, including horizontal blanking. Preserve line
origin, emission order and split offsets. Coalesce adjacent runs as in
[ADR-0005] §3. Use VID2 and AUD1 on canonical streams. Map SECAM luma
to eight colours in presentation (`VideoStandard::Secam`). Apply the
[TIA] §10 per-channel averages and nonlinear mono transfer, then
integer rate conversion to both lanes on the power-on 48 kHz grid.
Keep partial sums, filter history and sample index across cuts. DPC
music reaches AUDV through the CPU. There is no second mix input.

User crop wins over a calibrated absolute catalogue window. Treat
`legacy:` and uncertain crops as hints. Otherwise start with the
display layout's fixed 160-wide window, first line/height 23/228
(60 class) or 32/274 (50 class), counting the opening fragment as
line zero. For auto crop, take the first through last picture lines
with VBLANK clear in a qualified field. Use non-black picture extent
when VBLANK never asserts. Ignore empty candidates. Commit a candidate
after three consecutive complete aligned fields with the same bounds.
Thereafter ignore changes within one line at both edges and require
eight consecutive matching candidates for a larger shift. Invalid
fields clear pending votes and retain the current window. Reset votes
on discontinuity. This is a presentation choice for U-1457. It never
selects a crystal. Invalidate integer phosphor history on load, rewind,
run-ahead or geometry change.

Report stable rational `av_info().fps = H / (10,260 × L)`, reduced,
where L is 262 or 312 from the resolved display format, defaulting to
the console nominal. Report sample rate 48,000/1. Pace by **actual**
cut edges relative to one host anchor using H. Keep advertised fps
stable across fields.

**A2600 only.** Keep a rolling window in the [runtime driver] beside
the [pacer]. Other families retain their existing vsync behaviour.
Start on the timer. For each confirmed field take `FieldInfo.aligned`
and the tick difference d between `FieldInfo.end` and `FieldInfo.start`.
Require 16 consecutive aligned fields of the declared length L, measured
to the nearest whole line (`abs(d − 10,260 × L) < 5,130` ticks).
This admits small changes in the horizontal position of VSYNC fall.
For every full window call `vsync_interval` with the measured cadence
`16 × H / sum(d)`. Enable fixed vsync only if this running average
and the declared rate both pass the inclusive 0.2% check with the
same integer refresh multiple.
Return to timer pacing and clear the window on a failed check, a length
or alignment miss, VRR, discontinuity or failed present feedback.

At 60 Hz NTSC 262 fits (59.923 Hz), 263 does not (59.695 Hz). At
50 Hz PAL 312 always misses the window (0.279% error) while SECAM 312
fits (0.160%). Test a 262-line guest alternating the fall by three CC
as well as one alternating 262 and 263 whole lines.

Submit the actual indexed PCM count. The existing [audio ring][rate controller]
has a 60 ms target and 120 ms capacity. At target, both the buffered
audio and the free space cover the longest 43.4 ms field even with
rate correction. Keep that design. The [rate controller]'s smoothed ±0.5%
resampler trim handles residual drift (0.2% cadence plus 0.3% clock
budget). The timer absorbs sustained duration changes. `SLIP_LIMIT`
applies to **lateness** beyond the actual deadline. Above 50 ms
re-anchor host time at the current edge, without dropping guest time
or changing canonical PCM. Exercise 262/263 alternation, fixed 263,
312, repeated forced cuts and a host stall over 50 ms. Check bounded
fill, re-anchoring and identical digests with pacing disabled.

### Resolution and firmware

Use one pure `top_cart::a2600` resolver for library scan, open, headless
and future libretro, including pathless buffers. Keep archive and file
I/O in `top-content`. Recognize `.a26`. For candidates larger than the
[identifier]'s 32 KiB prefix, request the complete uncompressed member
for hashing and any required probes, as with `needs_board_digest`.
Apply the same rule to loose files. Never classify by a prefix digest.
Test two files with identical prefixes and different tails across hosts.

**Family selection.** After container and media validation, honour an
explicit family choice. Auto selects A2600 only for a full SHA-1
[catalogue] cartridge hit or a final `.a26` extension on the file or
archive member. A strong [cartridge] §§16–17 signature can only suggest
A2600. Without either automatic key, return typed ambiguity for an
undecided candidate and require an explicit choice before launch.
The 5200 and 7800 share sizes and `.bin` with the 2600. Size alone
never selects a family. Test a known digest, an unknown `.a26`, and
the same unknown bytes as `.bin` and without a name.

**Mapper selection.** Once A2600 is selected, apply [cartridge] §§15–18
in order of explicit scheme, full SHA-1 match, explicit inner-name
mapper suffix, then size/signature probes. Preserve
scheme, both ports, console, display format, window and per-field
provenance, including tentative defaults. Show conflicts and allow
override. Reject a malformed forced image without silent retry. Introduce
the complete scheme enum with tier 1, returning typed `UnsupportedScheme`
for recognized unimplemented boards. Add DPC, AR and remaining tier 2
schemes separately. Reserve DPC+/CDF/CDFJ/CDFJ+ for ARM7 and ELF for
later Cortex-M qualification. Classification does not certify boot.

Give AR a region-matched 2,048-byte Supercharger BIOS role in the
[firmware catalogue]. Accept verified digests only ([cartridge] §12,
NTSC SHA-1 `cd9d030a59f5bdcc88f1f80a6cc9fc2cd932f7db`). PAL SHA-1
remains unqualified (U-1446). Report missing or mismatched firmware
before installing a session. Execute the real loader from mode 0.
Synthesize tape in block order from validated 8,448-byte loads,
requiring an independently established header for bare 6 KiB. Feed
the comparator per [cartridge] §§12–13. No HLE fallback.

Keep `.wav`, `.mp3` and RIFF/WAVE out of general ROM scanning even
under misleading names. Only explicit Supercharger tape open accepts
WAV. Reject unsupported encodings. Extend [MediaControl] with optional
tape operations, default unsupported for other families. Start stopped.
Timestamp play, stop, rewind and load selection. Select by position
and header ID so duplicate IDs remain reachable. A BIOS request cues
the host to offer the next load. Preserve transport, waveform position,
level and fractional phase for replay.

### Power, input and identity

Power is the only machine reset. Use [ADR-0003] §9's durable seed and
versioned fill for undefined CPU state before reset dummies, RIOT RAM
and counter, cartridge RAM and undefined latches. Apply documented
presets, including [TIA]'s fixed cold fixture and mapper boot banks,
then durable data. A developer boot variation can draw and expose a
new seed in the host and vary eligible banks and TIA startup. Record
each choice. No core entropy.

Deliver ordered `HostEventKind` changes at their ticks. Game Reset
and Select are momentary SWCHB inputs. Colour/B&W and both difficulty
switches latch. Ground SECAM's D3 input. Use [I/O] §§1–12 for pin
resolution, including trigger edges between reads. Map analog devices
on the host to two u16 resistance steps per jack. Support joystick,
paddles, driving, keypad, Booster Grip, Mega Drive pad and right-port
SaveKey/AtariVox EEPROM first. Add mouse/trackball, two-port CompuMate
and MindLink later. Keep speech, Kid Vid, other Atari systems,
clone-specific models and a new libretro core outside this milestone.

Amended on 2027-01-01 (#5364): the XG-1 light gun is supported in both
jacks. It uses the optical model of the Atari 7800, which moved to
`top-a2600` so that both boards share one copy. The sensor follows the
TIA beam: an aim is a colour clock of the picture and a raster of the
field. [U-6600](../unknowns/U-6600-a2600-xg1-trigger-and-offset.md) has
what the sources do not settle. Kid Vid stays outside.

Start a distinct A2600 machine tag, behaviour epoch, Positional schema
and File chunks at version 1. Match the resolved profile, CPU variant,
TIA revision, clock/phase and tie rules, detector version, seed and boot
policy, switches, ports, mapper and memory geometry, audio model,
ordered patches, machine-altering settings and SHA-256 manifest of
guest images, tape and firmware across loads, movies and netplay.
Retain names and catalogue evidence for diagnosis only.

The ports in identity are the power-on devices. The device plugged into
each jack at a cut is state: it lives in the jack's chunk, and a
timestamped attach input changes it without a restart. It is recorded
like any other input, and the right-jack EEPROM block exists whenever
the identity allows that jack to host one.

The `CompuMate` keyboard is one device in both jacks: plugging it into
either port takes both, and plugging anything else into one of them frees
the other. A power-on configuration with it in only one jack is refused.

| Form | Required contract |
|---|---|
| Slot | Same-instance scalar continuations and stamped block pages at any exclusive cut, including mid-hold and mid-byte. |
| Positional | Fixed size per loaded configuration, exact schema and identity, bounded blocks and worst-case media patches for rewind and adapters. |
| File | Identity first, versioned chunks by stable instance path and block key, checksums and explicit migrations. Reference immutable media by hash. |

Separate board/time, 6507, TIA, RIOT, mapper, each port, transport and
mixer chunks. Save accepted events and cursor, held proposal, grant,
occupied interval, captured byte and effect/finish flags, bus residue,
timer and PA7 pipeline, motion and delay queues, beam, collisions,
detector, analog charge, input latches, mapper transactions, clock
remainders and audio history. Give volatile RAM, flash and EEPROM
distinct blocks. Keep debug history and output journals outside machine
state. Restore or invalidate derived caches.

The shared per-profile 32 KiB SaveKey/AtariVox image is external durable
media, erased to $FF when absent. Agree initial bytes for replay.
Snapshot the working image for rollback separately from immutable
identity. Save I²C lines, partial byte, page buffer, address and busy
deadline. STOP commits locally. Only confirmed dirty generations may
reach storage and receive acknowledgement, never speculative or
rewound output ([I/O] §11).

Validate versions, layout, lengths, checksums, required/duplicate chunks,
block geometry, domain, phase ranges and continuation invariants in
staging before commit. Reject atomically including live durable bytes,
events and output. Test malformed images and fresh-session continuation.
Append schema entries to `schemas/*.lock`, version layout changes and bump
the behaviour epoch for changed semantics. Extend [standalone_ids] with
Fast/Exact/Audit table, trace and File goldens. Require byte-identical
pre-existing identities.

### Options and claims

Apply the single [ADR-0005] §§8–10 gate before activation. Identified
stock media at native speed can qualify for Hardcore, Ranked and Verify
subject to each claim's rules. Opening the debugger leaves claims.
Refuse prohibited operations while a claim is held.

| Class | Atari examples | Compatibility and claims |
|---|---|---|
| Content | Resolved cartridge, tape and ordered patches | Match resulting identity, check eligibility |
| Configuration | Stock console, TIA revision, ports, RAM seed/profile, eligible boot bank policy | Match and record. Enforce claim seed restrictions and stock presets |
| Machine-altering | Forcing a different TV standard on an identified title, randomising undriven bits, fast tape load, cheats, debug mutation | Record changes, refuse under claims |
| Informed presentation | Object colours, hidden layers, raw beam view, debug stems | Outside compatibility, refuse under claims |
| Final presentation | Palette, integer phosphor, crop, aspect | Outside compatibility, admitted |

### Performance and acceptance

Catch TIA up locally at accesses, line ends, input or device deadlines
and exclusive bounds. Walk intermediate CC in order inside the chip.
Keep per-CC dispatch out of the global scheduler. Match a one-CC
reference across RSYNC, WSYNC waits and cuts. In `top-bench` record
instruction counts for a fixed synthetic kernel with capture and sound,
targeting **at least 10× real time on one profiling-host thread**.

Compile observation out of Play. Route all debug collectors through
one non-generic `A2600SharedObserver` in the session, with reversible
journals and no per-tool scheduler specialization. Use read-only taps
for layer views. Apply [CONTRIBUTING]'s release wall-time, peak RSS
and scheduler-symbol reporting thresholds. Compare tools on/off at
common cuts. Run synthetic timing and replay fixtures first, then
hash-identified boot milestones per scheme. No compatibility sweeps.

## Alternatives rejected

- **SECAM rate conversion or a separate domain tag.** Alternating
  44/45-tick clocks on the PAL grid complicates the fixed 135-tick
  grant. A new tag adds wire and decoder changes for a rate already
  expressible with a local Md epoch.
- **Gopher2600's next-wrap cut.** Waiting for h=0 moves the boundary
  after a qualifying mid-line fall and assigns the tail to the old field.
- **Stella's conditional 51-wrap timeout.** Its count depends on VBLANK
  and acquisition state. Repeated acquisition resets defeat a simple
  storage bound. An unconditional count guarantees progress.
- **Repeated lower bounds ([ADR-0005] §14).** Software can change VSYNC
  at successive bus strobes. Running to each earliest possible end
  requires repeated entries when a single pass can detect the fall in time.

## Consequences

The session must stage variable output and the host must tolerate
irregular delivery. Predicting a fixed 262/312 lines would move input
and split a software field. Cutting on rise would admit short glitches.
The absolute ceiling guarantees progress without modelling a particular
receiver's lock threshold. During long VBLANK-on stretches without
VSYNC, fields can last longer than Stella's, so frame-relative input
updates less often. Tick-stamped input keeps its original timing.
Hardware uncertainties remain in the headers.
This amendment changes only software-timed fields opting into this rule
and their frame-step target in ADR-0013.

[CPU]: ../../crates/top-6502/src/lib.rs
[TIA]: ../../crates/top-tia/src/lib.rs
[RIOT]: ../../crates/top-riot/src/lib.rs
[cartridge]: ../../crates/top-a2600/src/cart/mod.rs
[I/O]: ../../crates/top-a2600/src/io.rs
[top-a2600]: ../../crates/top-a2600/src/lib.rs
[eeprom]: ../../crates/top-a2600/src/eeprom.rs
[unknowns]: ../unknowns/INDEX.md
[clean]: ../process/CLEAN-ROOM.md
[Composition]: ../../crates/top-core/src/exec.rs
[ADR-0003]: 0003-state-model.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[pacer]: ../../crates/top-runtime/src/pacing.rs
[runtime driver]: ../../crates/top-runtime/src/driver.rs
[rate controller]: ../../crates/top-runtime/src/audio/mod.rs
[identifier]: ../../crates/top-cart/src/identify.rs
[catalogue]: ../../crates/top-cart/src/a2600_catalogue.tsv
[firmware catalogue]: ../../crates/top-content/src/firmware.rs
[MediaControl]: ../../crates/top-host-api/src/lib.rs
[standalone_ids]: ../../crates/top-systems/tests/standalone_ids/a2600.rs
[CONTRIBUTING]: ../../CONTRIBUTING.md
