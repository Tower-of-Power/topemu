<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0038 — Atari 7800 family

- Status: Accepted
- Date: 2026-12-22
- Scope: Atari 7800 NTSC and PAL, including the board's Atari 2600 compatibility mode ([M-A78 #535], [#612])
- Inputs: [SALLY], [MARIA], [Board], [Cart] and [A78], [POKEY wiring] and [POKEY], [I/O], [Expansion], [YM2151], [ORACLE0]

## Context

The 7800 can change its decode, video mux and interrupt routing with one
CPU write. The session runs one machine across this transition. The two
raster regimes share an oscillator, a CPU, a TIA, a RIOT, and an audio
timeline. The board owns the wires and cycle phases. The session owns
publication, content loading, replay and confirmed storage.

Use the merged specifications under the [clean-room policy]. [ORACLE0]
qualifies presented raster and mixed audio capture from A7800 v5.2 on both
profiles. A7800 and MAME count as one lineage. A frame digest or the BIOS
logo witnesses presented output. Cycle ordering needs project bus, pin and
timestamp traces. A hardware claim about the exact edges needs a hardware
capture. Use Stella for 2600-mode comparisons and retain the evidence
grades and unknowns in the source specs. The key independent precedents are the 2600 detector, the NES
profile-local domain and state compatibility, and the PCE, GBA and Jaguar
board tie orders and peripheral ownership. [ADR-0020], [NES], [PCE],
[GBA], [Jaguar].

## Composition and ownership

| Owner | Contract |
|---|---|
| `top-core::a7800` | `System<A7800>` and the machine continuation. Keep decode, bus residue, grant and effect times, INPTCTRL, physical CPU/DMA ownership, chip instances, interrupts, mixer state and frame-boundary detection here. The board takes resolved media and configuration without host I/O. Amended 2026-12-22 (architecture phase 1): address decode, `INPTCTRL`, the bus residue and the PCM mixer are implemented in `top-a7800`; the machine here owns the instances and drives them. Amended 2026-12-23 (architecture phase 2): the host-facing methods are the extension traits `A7800Ext`, `A7800StateExt` and `A7800DebugExt`, and the module uses only the public kernel API. |
| `top-a7800` (new, created by #669) | Family cartridge scheme logic and passive board descriptions of active banks, RAM and fitted devices. Start with one module per tier-1 scheme. The interface takes a bus master established by the board. Expansion devices, console address priority, bus holds and IRQ wiring stay in `top-core::a7800`. Keep the flat implementation in the core at #645 and move its scheme logic in #669. Amended 2026-12-22 (architecture phase 1): the mapper logic now lives in `top_cart::a7800::mapper`. `top-a7800` is the family hardware crate and holds the units that need no kernel: the console bus with its address decode and priority, `INPTCTRL`, boot ROM, the cartridge slot, cartridge POKEY wiring, HSC, XM, the controller jacks and their devices, frame receipts and the PCM mixer. It contains `top-a2600` hardware, as the console does. Bus holds, the slot calendar and IRQ sampling stay in `top-core::a7800`. |
| `top-maria`, `top-6502`, `top-riot`, `top-tia`, `top-pokey`, `top-ym2151` | Device logic in device clocks. Reuse shared Sally from #479, including its whole-cycle HALT contract, and chip-local state and schemas. The board converts device time. |
| `top-cart::a7800`, `top-content` | The no-std parser, stripped payload, catalogue facts and resolved typed config live in `top-cart`. File/archive I/O, accepted suffixes and firmware lookup live in `top-content`. |
| `top-a2600` and `top-tia` | Share 2600 cartridge schemes and EEPROM protocol, and the TIA timing and VSYNC detector. Extract or parameterize the clock-dependent seam in its existing owner. `top-core::a2600` keeps the standalone 2600 bus, timebase and composition. |
| `top-audio`, `top-session`, `top-runtime` | Put the integer audio projector in `top-audio`. `A7800Session` owns the host-facing buffers, compatibility checks, options, journals and durable writer. Runtime dispatch and pacing consume the resolved profile and the actual cut. |

Family crates follow the dependencies of [top-a2600], [top-neogeo] and
[top-ngp]. For the existing chip-layer registration, declare `layer = "chip"`
under `[package.metadata.top-arch]` in the crate manifest. Keep chip and mapper
logic integer-only and free of serde and host I/O.

## Timebase

Use the new append-only `DomainId::A7800 = 17` for both board profiles.
The reservation follows [PCE] 13, [GBA] 14, [Jaguar] 15 and [PC-FX] 16.
When #626 implements the tag, verify the reservation against main and
every codec, preserving all allocated tags. Use an immutable
`A7800TimingProfile::{Ntsc, Pal}` and `A7800Timebase` in `top-time`.
Expose `Time::a7800`, with `Composition::REFERENCE_DOMAIN` set to the
new tag. Every external time stream also binds the profile. A timestamp's
bare tag and edge cannot distinguish two rates.

The PAL SC-3000 precedent uses a private meaning of `Md` within one
composition. The shared MD rate and constructor continue to mean
different things ([top-time] lines 30–55 and 210–229). The 7800 tag keeps
those edges out of 7800 stops, observation streams, saved receipts and
input queues by construction. Follow [ADR-0016] for the boundary checks.
No conversion uses the nominal 11.25 MD ticks per master clock.

| Period or rate | NTSC | PAL |
|---|---:|---:|
| Master clock, Hz | 315,000,000 / 22 | 14,187,576 |
| Board reference, ticks/s | 157,500,000 | 156,063,336 |
| Master period | 11 | 11 |
| MARIA dot / line | 22 / 9,988 | 22 / 9,988 |
| MARIA field lines / ticks | 263 / 2,626,844 | 313 / 3,126,244 |
| TIA colour clock / normal TIA line | 44 / 10,032 | 44 / 10,032 |
| CPU fast / slow cycle | 88 / 132 | 88 / 132 |

The ×11 lattice represents the NTSC crystal exactly. PAL uses the integer
master from [Board] lines 37–51, which derives from A7800's profile.
Clock devices locally and use checked wide intermediates for products,
rational conversion and deadline arithmetic. A live time has edge
strictly below `u64::MAX`. Accept ordered same-profile reference bounds in
the board's tag, including equal endpoints. Reject reversed bounds,
foreign domains and profile mismatches at ingress. Never wrap or rebase a
live timeline. A successor beyond the live horizon produces a typed
time-exhaustion stop. Per-profile normal frame bounds are in the table.
A 2600 field is bounded by 675 actual TIA wraps, at most 6,771,600 ticks.
Bound capture to the largest supported raster and that maximum audio
interval, including the opening partial line and PCM edge rounding.

On power-on anchor independent clocks, CPU phase and 48 kHz phase to tick
zero. Share the same TIA, RIOT and CPU across the compatibility transition.
Count RIOT timer cycles from the board's continued CPU-period cadence,
including RDY and HALT waits. Deliver native colour clocks and CPU-cycle
counts to the reused TIA and RIOT. The current [TIA timing] shell exports
MD-specific period constants alongside native 228-clock horizontal
state. Use the latter and the shared detector with board-supplied edge
times. Preserve the 2600 constants and their serialized uses.

The XM YM2151 is 315,000,000/88 Hz in both profiles. Its POKEY runs at
half that rate. Schedule the nth oscillator edge at
`ceil(n × ticks_per_second × 88 / 315,000,000)`, counting from edge 1.
The YM period is 44 ticks on NTSC. Use a saved rational remainder or
equivalent edge index on PAL. XM POKEY counts every second crystal edge
and its half-clocks fall on the intervening edges. Every 64th YM input
edge produces a stereo frame in chip order. Preserve calendar phase
while decode is closed. Clock, timer and frame effects at a tied XM edge
precede its addressed register transfer ([Expansion] lines 199–215,
[YM2151] lines 92–115 and 442).

### Shared ingress and pacing

| Seam | Required update in #626 |
|---|---|
| Time, state and observations | Extend the discriminant and constructor in [top-time] (lines 60–89 and 186–205), the `Pod<DomainId>` and snapshot decoders in [state codec] (line 363) and [snapshot] (line 453), and the observation decoder in [observe] (lines 523–542). Audit timestamp and source routing in `top-host-api`, state manifests, trace labels and movie/peer decoders. Keep the legacy `PinDomain` descriptor byte-identical. Existing tags and old versions keep their meanings. Check bounds at machine/session ingress even on paths that used `Time::md` for another family. |
| Source and family | Append `Family::Atari7800` (label **Atari 7800**), `SourceId::Maria` and any parallel host-visible source registration. Append `GuestCpu::Sally` and `GuestCpu::MariaDma`. Append firmware slots and the Pause event defined below. Unwired launch and debug paths return typed unsupported results. |
| Debug and runtime | Add optional, read-only Sally, MARIA, TIA, RIOT, POKEY and cart/expansion probes and expression names `sally`, `maria`, `tia`, `riot`, `pokey`, `beam_x`, `beam_y`, `zone`. Append `StepUnit::MariaZone` and `StepUnit::MariaDli` for next zone entry and delivered DLI. Register A7800 dispatch for `RuntimeSession` and `RuntimeRewind`, and stage counters for Sally, MARIA DMA, raster, audio and board I/O. The A2600 runtime adapters are in [runtime] lines 967–1088. |

Pace audio and video from the resolved integer rate. Report exact rational
fps as profile Hz / MARIA field ticks for 7800 presentation, and
profile Hz / (10,032 × 262 NTSC or 312 PAL) for 2600 presentation.
Update the advertised geometry and rate at the hand-off publication.
Use elapsed actual emulated ticks from one host anchor for pacing across
the transition and irregular fields. The runtime accepts a rational rate
and advances its host anchor by actual edges ([runtime] line 280,
[pacer] lines 222–268). Use 48,000/1 for audio. Use time pacing for
2600-mode and transition intervals. A stable 7800 cadence may use the
existing runtime refresh lock when it satisfies that lock's tolerance.

## Board events and ties, revision 1

Use `Cpu<Sally>` from #479 with the shared grant/effect/completion
interface ([SALLY] lines 685–718, [Sally API] lines 98–115, 458–475).
Decode the request and its speed from `proposal()` at grant, even for
dummy transfers. Keep the granted master, address/masks, speed, captured
result and effect and completion flags in the receipt. At grant `g`,
Φ2 rises after 44 or 66 ticks and falls after 88 or 132 ticks. Bus
strobe, read capture and pin sample are at `e=g+77` or `g+121`, one
master period before falling. Use `grant(id, g, Timing::timed(e, e, end))`,
then `effect` and `sample` in the order below. Sample INPT after all
input and delayed optical events at the capture tick. At `end`, call
`complete` with that absolute edge. Its result is elapsed service
already accounted for by the board. Use `end` as the next CPU boundary
unless the board withholds grant. Any additional wait belongs in the
board receipt or pre-grant hold. Lines and speed changes never reset
phase. The receipt API requires both effect and sample strictly before
end and consumes each once ([6502 bus API] lines 82–114 and 177–286).

As in [Atari 5200] §3, HALT denies all proposals and RDY denies only
`would_read_now()` proposals. Supply `hold(id, lines)` with pin samples
on denied cycles. During a MARIA RDY wait without HALT the pending read
drives its address at its decoded speed. Observe the held pins without
repeating device effects. The successful retried read alone transfers and
retires. HALT suppresses SALLY's internal cycle and transfer. It retains
NMI edges without advancing the poll pipeline. Preserve a pulse that
entirely crosses a hold by delivering its assertion and deassertion in
order to the pending proposal through `hold`. If an access is already
granted, stage its undelivered NMI edge for the next eligible sample.
Use the live IRQ level on the first granted sample. The current core
latches NMI during `on_hold` and polls IRQ when `complete` advances the
CPU ([Sally API] lines 795–829 and 874–890).

The 5200 clocks its one POKEY in fixed ANTIC slots and supplies live
controller pins. On the 7800, the connector clock continues over slow
accesses, DMA and RDY waits, with nominal fast periods during DMA, and
cart POKEY has the idle/open pins in [POKEY wiring] quirk 16. In locked
2600 mode every cycle or wait uses the slow cadence and cart POKEY is
absent from the selected slot. Use the shared POKEY native half-clock API from #673, as specified in
[Atari 5200] §5. Call `clock_half` at each scheduled edge with idle KR1
and KR2, then apply any addressed read or write and inspect
`irq_asserted()` and `audio()` ([POKEY API] lines 659–839).
Give each connector POKEY one full-clock visit at the modeled late-Φ2
strobe of each slot (real or held), with native half-clock edges at
its phase midpoint. Tag a POKEY write to the same full-clock visit, after
due chip events. The XM uses its own oscillator. [SALLY] lines 90–150
and 280–353, [POKEY wiring] quirks 9–10 (U-1837).

Process the following ties in order within an edge. A selected bus effect
happens once. Advance independent chip deadlines and timestamped inputs
through that tick first, except for the explicit raster and IRQ orders
below. Same-tick host events use journal sequence.

| Tie | Observable result and witness |
|---|---|
| HALT, CPU access and slow cycle | Finish an issued cycle, whether read, write, dummy or stack push. Latch an eligible dot-28 request and arbitrate it before any new grant at that boundary. The two-write INPTCTRL gate uses state after older in-flight effects at the tick. A pending write loses grant like a read. HALT takes priority over RDY. Witness a fast read and a slow write, each with a request before, at and after completion. Include a phase carry across a line and a denied RMW write. |
| CPU write to MARIA and scan-out | Complete dots strictly before the strobe using old registers. Apply the write and emit a dot starting at the same tick using the new registers. A dot already emitted retains its old code. The eligible pass and buffer swap at that tick see the new CTRL. Witness palette, BACKGRND and CTRL writes straddling a dot and the dot-28 decision. |
| Bank hotspot and MARIA read | Apply the granted CPU write at its strobe, including when ROM reads at that address are overlaid by BIOS. A pending/grant-denied write has no effect. Any following DMA read sees the resulting mapper state and its own master view. The old CPU receipt retains its grant-time decode and sampled byte. Witness both orderings at the first DMA read and an Activision write under the BIOS. |
| WSYNC and dot 0 | Expire the old line's wait first. A MARIA WSYNC strobe at dot 0 arms the new line's wait. RDY holds the next read, while writes still complete. TIA WSYNC in 7800 mode leaves SALLY running. Use shared TIA WSYNC/RSYNC ordering in locked 2600 mode. Witness consecutive writes and a line release with HALT still asserted. |
| DLI and WSYNC/HALT release | Interpret the first DLL entry and incoming-zone DLI per MARIA quirk 9. On the logical release deadline latch the NMI edge ahead of the first resumed cycle, even with RDY still low. The first grant is at the next eligible boundary on the continuing clock. Preserve pending edges through holds. For U-1902 choose the existing Sally cycle-5 loss provisionally (discard a DLI first sampled during the IRQ/BRK status push if cycle 4 chose IRQ/BRK). Apply the shared cycle 1–4 and 6–7 rules too. Witness a pulse within a hold, releases around a cycle boundary and a held status push. |
| POKEY IRQ and CPU sample | Run chip timer events and same-edge register effects in the order specified by [POKEY] behaviour 7. Resolve active-low wired OR after both, and sample the result at the granted cycle's pin-sample edge; completion consumes that sample. RDY has pin samples but advances no CPU polls. HALT retains NMI edges and has no IRQ poll. An IRQ pulse entirely within HALT is invisible. Disconnected chips still update IRQST. Witness IRQEN and timer completion around a CPU sample, and a disconnected or masked source. |
| INPTCTRL and bus/mux | At the first accepted write effect commit lock, MARIA enable, BIOS select and TIA video select together. Keep the current granted decode and never reissue its transfer. New selects, HALT/NMI eligibility, controller enables and output mux are visible to same-edge downstream work. If the lock disables MARIA, suppress undelivered MARIA requests and abandon new DMA work, preserving an already latched CPU NMI. The first subsequent grant uses the new decode and rate. Witness mode writes around a mux sample, a DLI/ownership decision and a later write after lock. |

Test each row with the competing event at `t−1/t/t+1` in reference
ticks. Use scheduler-level injected edges for orderings that normal bus
phase cannot produce, and reachable legal sequences at board level.
Compare exact-target stops before and after the tie with uninterrupted
execution. During DMA the board gives MARIA the bus only after an in-flight
CPU receipt finishes. The baseline uses the charged compatibility
schedule of [MARIA] quirks 6–9 (lines 264–404). Walk the logical bus
transaction in spec order starting at grant, with a resumable cursor and
an ordinal for equal-tick reads. The charged deadline stays relative to
dot 28, including the cutoff and rollover costs. The cursor is saved
across a debugger stop between logical reads at one tick. At a public
exclusive cut all unconsumed work at the cut is pending. The grant,
deadline and ordinal are deterministic scheduling conventions
(U-1802, U-1803, U-1809, U-1811, U-1812, U-1815).

## Frames, presentation and canonical sound

Before and after the BIOS enables MARIA, use its free-running vertical
counter. Close a normal 7800 interval just before line 0 dot 0. Bit 1
gates DMA, NMI and board decode. Bit 3 independently selects the pin's
video source, as described in [Board] lines 83–104 and 197–211. Unlocked
changes of either bit leave the publication regime on MARIA timing.

On the first write locking the board with bit 1 clear, switch frame
regimes at the bus effect `e`. Close the outgoing interval early at the
exclusive cut `e+1`, once, with an explicit hand-off reason and
`aligned=false`. If this equals a pending normal end, use the hand-off
reason and publish only once. Assign video samples by emission timestamp
and actual mux at that timestamp. Start the new interval with TIA beam
and clock phase intact, with current VSYNC pin level, unarmed qualifier,
zero counted wraps and no previous qualified endpoint. The lock resets
neither TIA nor RIOT state and neither audio phase nor CPU continuation.
No further MARIA boundary controls publication. If the video mux has
selected MARIA while bit 1 is clear and locked, emit blank MARIA codes
on that source while using TIA timing to discover boundaries. This retains bit 3 as the
independent video select, even on an unusual lock value. The stock
`$FD` path selects TIA.

In the 2600 regime use [ADR-0020] §2.1 exactly in TIA clocks. Use real wraps
including RSYNC, qualify a falling VSYNC after two wraps high, and force
a cut at the 675th wrap. A concurrent qualified fall wins. A stuck high
must fall and rise before rearming. Stage TIA writes for their next
colour-clock effect and discover the cut before stepping past it
([TIA timing] lines 1022–1091). The bound is counted from hand-off or
last cut. Only two consecutive qualified endpoints mark an aligned
field. Persist the regime, hand-off reason/sequence, detector progress
and boundary receipt even without capture. Reuse the board-level
detector from `top-tia` and share the session's detected-cut capture and
publication logic with A2600. Use family-local `frame_cut=3` for this
hybrid convention in movies and peer identity.

Canonical video uses timestamped spans on the native grid. For MARIA
keep all 454 dots and all lines, including blanking and both borders.
`PixelCode` bits 7–0 carry the post-colour-kill DAC byte, bit 18 marks
blanking, bit 19 flags border, and bit 20 flags colour kill for driven
dots. Blank payload is zero except for blanking. `SourceId::Maria` is a
paletted source. Use `Aperture::FullRaster` and `Parity::Progressive`
([video ABI] lines 49–74 and 126–172). TIA emits its own colour codes and
blanking across its full 228-clock raster. Keep source identity on each
run and a mux track when selection changes. Follow [ADR-0005] §3 and
[ADR-0030] for canonical spans and VID2. With TIA video implemented, capture both source rasters from the
beginning of an interval that can change source. If it does change,
encode each raster unoccluded and express the selection as maximal runs
in reference ticks relative to the frame regime's line origins, split
at each line boundary. Fixed-source intervals serialize only their
selected source. Present an ordinary fixed-source interval in that source's
geometry. For a partial hand-off or an interval with more
than one output source, record its timed video, deliver the preceding
complete picture (blank if absent), and publish its elapsed time and
indexed PCM normally. A mid-field file restore with no matching capture
prefix also repeats the preceding picture or supplies blank until a
complete presentable interval. These presentation decisions affect
neither digest generation for complete intervals nor guest state.

The stock MARIA crop is `x=[134,454)`, `y=[16,259)` NTSC or `[16,309)`
PAL, including the comparator-blank last row of the reference crop.
Offer full raster and a centered safe-TV crop 192/240 lines high,
starting at 41/42 respectively at the same width. TIA uses the ADR-0020
layout including a 160-wide active window and the 60/50-class defaults.
Use 4:3 display aspect for the default crop, with a user aspect override.
Region palette, integer composite artifact rendering, aspect and crop
are presentation. Adjacent dot codes may feed the artifact renderer.
Reference capture crops in ORACLE0 are separate comparison transforms,
with region, explicit rectangle and palette included in each witness
([MARIA] lines 113–134 and 418–468, [ORACLE0] lines 53–75). No presentation
setting changes clocks or optical samples.

Use AUD1 with the integer 48 kHz grid from [TIA mixer] lines 12–26.
Hold the TIA mono level, negated POKEY pin levels and summed YM left and
right. Integrate their sum over the actual PCM interval, truncate
`area/(2 × interval)` toward zero, clamp to i16 and copy to both lanes.
Apply the factor of two in every mode. A tied level change belongs to
the new interval. Retain the output index, signed partial area and held
levels at a cut. TIA keeps its own colour-clock audio phases through the
mode change, while disconnected cart/XM contributions go to zero at
lock. Frame zero is zero. Keep individual stems available only through
opt-in inspection. No canonical DC removal or additional filtering.

## Launch, firmware and input

| Firmware slot | Image role | Size and SHA-1 |
|---|---|---|
| `A7800NtscBios` (`a7800-ntsc-bios`) | Required NTSC boot | 4 KiB, `d9d134bb6b36907c615a594cc7688f7bfcef5b43` |
| `A7800PalBios` (`a7800-pal-bios`) | Required PAL boot | 16 KiB, `5a140136a16d1d83e4ff32a19409ca376a8df874` |
| `A7800HscRom` (`a7800-hsc-rom`) | Required for stand-alone HSC, optional for XM | 4 KiB, `a3af676991391a6dd716c79022d4947206b78164` |

Resolve by role, length and catalogue hash before reset. For missing BIOS
return typed **BIOS missing** naming the region and required role.
Distinguish a wrong or ambiguous image. Run the exact supplied BIOS from
reset, without HLE. PAL populates `$C000–$FFFF`. NTSC populates
`$F000–$FFFF` and the rest of the overlay reads `$FF`. Overlay priority
applies to reads. Software controls classification, animation and
cartridge entry. An empty PAL slot uses the real built-in path when the
pinned BIOS selects it. Without the HSC ROM reject stand-alone HSC;
allow explicitly selected XM with its ROM window reading `$FF`
([Board] quirks 3 and 14–20, [Expansion] quirks 1–3).

Keep vendor signing keys external. Only an authorized key holder signs
a project fixture with a vendor key, using local tooling that receives
the key file through an explicit environment variable. The repository,
logs and CI contain no vendor key, firmware or generated fixture bytes.
Gate real-BIOS and authorized signed-fixture tests on the environment,
with a clear skip reason when inputs are missing. Synthetic key material
can cover isolated signer/verification interoperability. For BOOT, a
positive NTSC witness needs both the logo and a unique verified entry
marker from the externally supplied authorized fixture. The negative
witness needs the fallback write, latch and backing-map selection.

For `.a78`, route to Atari 7800 even when parsing returns a typed error.
For a raw BIN or anonymous archive member use the single family resolver
in [identify] (lines 33 and 1245). Explicit compatible choice wins.
Recognize firmware roles before treating known firmware as a game,
including the HSC ROM as `Foreign::Firmware`. Recognize the Monitor
Cart as development cartridge media using the catalogue. Use the
complete stripped payload digest and length for catalogue lookup, also
for archive members. A recognized envelope or known content hash is
strong evidence. Retain strong MD and known 2600 evidence. A plausible
7800 footer and size are only corroboration. Return typed ambiguity
on a strong tie or weak evidence alone. Expose explicit family and
board selection. Validate the A78 envelope and its v4 precedence even
with explicit choice. Exact catalogue facts fill gaps. A modeled
hardware conflict between header and catalogue diagnoses the fields and
requires explicit resolution ([A78] quirks 1–5). Keep unmodeled devices
and unknown active selectors in the typed unsupported result. For bare
7800 media with a validated flat configuration and no region or port
information, default to NTSC and ProLine on both ports. An explicit
`none` is a fitted empty jack.

Input is timestamped at the board edge with a stable order for equal
ticks. Ports are 0 and 1. Use `Pad` for ProLine and SNES2Atari, with
libretro B for the left ProLine button and A for the right. Reuse the
SNES wire order in [I/O] quirk 27, and the shared `Trackball`,
`AtariPaddles`, `AtariDriving` and keypad events for compatible
controllers. Use `Mouse` with the shared 2600 axis and button convention
for an explicitly resolved ST or Amiga mouse. Use `AtariSwitches` for Reset, Select and Difficulty,
ignoring its Colour field on a 7800, and add `AtariPause { pressed: bool }`
for the active-low momentary SWCHB D3 input in both regimes.
`Reset(PowerOn)` is the only machine reset. Retain effective power-on
switch presets in identity. Reuse `Gun` for XG-1 with `secondary=false`,
`buttons` bit 0 for trigger, `x` in active 160-wide pixel units and
`y` the absolute native beam line. Resolve host calibration before
journaling. Offscreen aim cannot trigger the sensor. The event layouts
are in [host events] lines 240–274 and 311–409.

Use the digital optical model in [I/O] quirks 12–19. Look back 56 MARIA
dots or 28 TIA colour clocks, using the emitted sample's colour and
blank/display flags. A driven nonzero MARIA colour, or nonzero TIA
colour in 2600 mode, inside the strict radius-8 window is light.
Display-disabled and blank samples are dark. Trigger is a separate
SWCHA wire independent of sensor response. Clock transitions into the
TIA latch even when software misses a pulse. Retain bounded canonical
raster history and pin state when the gun is fitted, independent of
video capture. This is the provisional policy under U-1843. Preserve
RIOT DDR and button-mode gates and pin polarities from the I/O spec.

## Identity, state and durable storage

Hash the header-stripped payload with SHA-256 and bind its length as a
`u64`. SHA-1 is the catalogue cross-reference. Bind family, board
revision/profile, time domain and timing profile, selected game hardware
and mapper, detailed RAM decode and backing, fitted sound devices and
each IRQ route, ordered pass-through profile, both resolved power-on
controllers and switch settings, firmware role/class and SHA-256/length
for every installed image, explicit absence of optional fitted media,
effective power-on seed, initial durable image lengths and hashes,
applied patches in order, and versioned bus, optical, audio-projection
and frame-cut conventions. Compare canonical resolved fields even for two
images with identical payloads. Treat file names, hint provenance and
user presentation as metadata. Apply [ADR-0003] §9's deterministic
power-on seed only to unspecified volatile bits, using stable device
order; fixed reset registers, initial banks, open-bus contract and erased
durable defaults keep their specified values. A developer random seed
must be drawn by the host before launch and the effective value recorded.
No host randomness, thread time or clock time enters the core.

| Form | Contract |
|---|---|
| Slot | Same-instance continuation with scalar versioned state and stamped pages at any exclusive cut. |
| Positional | Fixed geometry per resolved identity, schema and epoch. Use for rewind/adapters. Validate the whole candidate before installing it. |
| File | Identity followed by versioned, checksummed chunks by stable instance path and block keys, with immutable media referenced by identity. Output prefix is an optional session chunk tied to the same cut. |

Use machine tag `A780`, behaviour epoch 1 and tie revision 1.
Start File and Positional layouts at 1.
Use family-local chunk keys `A7BD` (board/time/input and boundary queue),
`A7CP` (SALLY), `A7MA` (MARIA), `A7TI` (TIA), `A7RI` (RIOT), `A7CT`
(cart), `A7IO` (ports), `A7EX` (expansion and durable devices), `A7PK`
(POKEY per physical chip), `A7YM` (YM2151) and `A7AU` (audio). Use stable
board/cart/expansion instance paths for repeated devices. Store mutable
RAM, line buffers, battery RAM, HSC SRAM and EEPROM in separate blocks
under their owning chunks. First layouts start at version 1. Keep the
grant and partial DMA cursor, IRQ/NMI, RDY, bus residue, detector, raster,
optical history, controller charge/latches, save-protocol continuation,
oscillator remainders, mixer and event cursor. Rebuild derived caches;
debug history and durable writer acknowledgements remain session data.
Reject atomically on mismatch or malformed layout, bounds, missing or
duplicate required blocks, checksums, invalid timing/phase or violated
continuation invariants. Append to `schemas/a7800.lock` and
`schemas/shared.lock` as applicable. Append versions or bump the behaviour
epoch for incompatible changes. Add the family fixtures to
[standalone IDs] and keep existing goldens and wire IDs byte-identical.

Movies and peer receipts bind the same resolved identity and initial
durable bytes, with exclusive `Time` cuts. Use an independently versioned
family event codec with explicit append-only operation IDs, fixed-width
little-endian fields, a reference edge `u64` and a monotonically
increasing `u64` ordinal. For A7800 codec v1, the opcode is a byte:
`1 Pad`, `2 Gun`, `3 Trackball`, `4 AtariSwitches`,
`5 AtariPaddles`, `6 AtariDriving`, `7 AtariKeypad`, `8 Mouse`,
`9 AtariPause`. Encode named payload fields in host API order except the
unused Colour bit, which is omitted. Booleans are one byte (0 or 1).
Power creates a new movie segment with its own start identity. Resolve
ports before power, and require a new launch for changes in fitted
peripherals. Unknown opcodes and unsupported device/event pairings are
typed errors. Validate domains, event shape, ranges and ordering before
consumption. Record inputs accepted at a cut even when
their effects are still pending. Play, stepping, replay and restored
continuations consume the same journal. Predict only input in rollback.
Compare confirmed receipts and publish effects once by cut and ordinal.
Use one retained pass for confirmed output/side effects; run-ahead
presentation is disposable. [ADR-0005] §§10, 14 and [A2600 session] lines
294–334 and 913–952 provide the session precedents.

HSC SRAM is one 2 KiB store per timing profile shared by stand-alone HSC
and XM across titles. SaveKey/AtariVox is a separate 32 KiB EEPROM store
per 7800 timing profile, shared across eligible carts and both 7800
operating modes. The standalone 2600 family keeps its own store.
Battery-backed cartridge RAM uses a per-title key including payload
identity and resolved battery geometry. Start absent HSC/EEPROM images
erased to `$FF`, load existing images before permitting writes, and
store only guest-visible nonvolatile regions. The board changes its
working bytes at the specified device effect, including EEPROM's STOP
page commit. Snapshots carry that working view, independently of the
cold identity digest. Only dirty generations from confirmed retained
frame ends may reach the atomic host writer. Speculative/rolled-back
results never become host writes, including on unload. If a rewind
or external load diverges from a store's last locally confirmed bytes,
detach that store for the rest of the session. Continue with private
working bytes in state. Reopen to take on the host's current generation.
Use CAS/generation checks for competing sessions and idempotent write
acknowledgements. This extends the [A2600 session] lines 861–937 pattern
to HSC and cartridge RAM. Confirmed peer play uses a private working
image unless one writer owns the store and peers agree on its starting
generation.

## Options, diagnostics and performance

Apply the shared [ADR-0005] §§8–10 gate before changing an option or making
a claim. Launch settings below apply on cold power, except presentation
and timestamped inputs. Stock identified media and firmware on matched
profiles at native speed can qualify for Hardcore, Ranked and Verify
when their separate rules allow it. Entering debug ends active claims.

| ADR-0005 class | Atari 7800 contract |
|---|---|
| Content | Cartridge, installed firmware by role, durable start images and ordered content patches. Bind identity and apply the claim's media rules. |
| Configuration | Region resolved for the title; stock console and attached devices; initial switches, ports and deterministic seed. Explicit Hardware 7800 for a 2600 title is an identity-bound stock board choice. Hardware 2600 stays the default for those library entries. |
| Machine-altering | Forced mismatched TV, non-stock execution rates, random undriven bits, fresh random seed, bus/register cheats, debug mutations or signature/BIOS bypass. Refuse under claims. Expose no bypass or random open-bus option in the initial release. Developers can use synthetic bus fixtures outside product launch. |
| Informed presentation | Beam, DMA/zone overlays, layer and audio stems. Keep out of compatibility and refuse under claims. |
| Final presentation | Palette, artifact filter, crop, aspect, output gain and display scaling. Admit under claims and keep out of machine identity. |

Retain the existing `u128` [GuestLatch] (lines 401 and 619–652). The
highest current rule is 68 (line 198). Append 7800 rules and assert that
all latch indexes fit. Append diagnostic IDs for a truncated MARIA
object, admitted list exceeding its bound before termination, DLL/DL
fetch outside configured RAM/ROM, mode change while DMA is pending,
DLI while a preceding DLI is pending or active, an identifiable locked
INPTCTRL write attempt, BIOS fallback, evidenced header/catalogue
conflict, uninitialized volatile RAM read, dummy hotspot switch,
Sally JAM and a POKEY that remains in INIT when configured audio is
driven. Normal TIA writes in the alias window and a wrapping stack
pointer alone supply no evidence of a fault. Report cartridge loader
findings at resolution. Attribute DMA rules to `MariaDma` and CPU
transfers to `Sally`. Track diagnostics and watch evidence in reversible
observer journals outside canonical state.

Use hook-free Play and one non-generic `A7800SharedObserver` for debugger
collectors, with passive reads of the existing machine continuation.
Retain timing/optical work only as required for fitted devices. Batch
chip-local advancement up to the next bus, raster, pin, input,
observation or caller boundary. Preserve the reference sequence across
cuts with outputs off and on. Require equality of bus events, joined
pixels, PCM, effects and final state. In `top-bench`, run a fixed
synthetic workload with BIOS-independent test setup, sustained MARIA DMA,
TIA audio and cartridge mapping. Gate regressions by retired host
instruction count on the same workload and build, including capture and
sound. Separately report the ≥10× native real-time target as emulated
seconds / wall second, on one named host thread and workload with
observer support compiled in and collection off. Apply CONTRIBUTING's
LTO and scheduler-instantiation thresholds.

## References

[clean-room policy]: ../process/CLEAN-ROOM.md
[M-A78 #535]: https://github.com/Tower-of-Power/topemu/issues/535
[#612]: https://github.com/Tower-of-Power/topemu/issues/612
[SALLY]: ../../crates/top-6502/src/lib.rs#L75
[Sally API]: ../../crates/top-6502/src/cpu.rs#L458
[6502 bus API]: ../../crates/top-6502/src/bus.rs#L177
[Atari 5200]: 0036-atari-5200-family.md
[MARIA]: ../../crates/top-maria/src/lib.rs#L22
[Board]: ../../crates/top-a7800/src/board.rs#L37
[Cart]: ../../crates/top-a7800/src/cart/mod.rs#L8
[A78]: ../../crates/top-cart/src/a7800/mod.rs#L69
[POKEY wiring]: ../../crates/top-a7800/src/sound.rs
[POKEY]: ../../crates/top-pokey/src/lib.rs#L238
[POKEY API]: ../../crates/top-pokey/src/lib.rs#L659
[I/O]: ../../crates/top-a7800/src/io.rs#L120
[Expansion]: ../../crates/top-a7800/src/expansion.rs#L129
[YM2151]: ../../crates/top-ym2151/src/lib.rs#L92
[ORACLE0]: ../tools/A7800-ORACLE.md
[ADR-0003]: 0003-state-model.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0016]: 0016-neo-geo-cd-family.md#one-time-grid-and-one-field-rate
[ADR-0020]: 0020-atari-2600-family.md
[ADR-0030]: 0030-pixelcode-and-source-id.md
[NES]: 0029-nes-family.md
[PCE]: 0033-pc-engine-family.md
[GBA]: 0034-gba-family.md
[Jaguar]: 0035-atari-jaguar-family.md
[PC-FX]: 0037-pc-fx-family.md#31-domain-and-grid
[top-a2600]: ../../crates/top-a2600/Cargo.toml
[top-neogeo]: ../../crates/top-neogeo/Cargo.toml
[top-ngp]: ../../crates/top-ngp/Cargo.toml
[top-time]: ../../crates/top-time/src/lib.rs#L30
[state codec]: ../../crates/top-state/src/codec.rs#L363
[snapshot]: ../../crates/top-state/src/snapshot.rs#L453
[observe]: ../../crates/top-bus/src/observe.rs#L523
[video ABI]: ../../crates/top-bus/src/av.rs#L125
[TIA timing]: ../../crates/top-tia/src/lib.rs#L853
[TIA mixer]: ../../crates/top-audio/src/a2600.rs#L12
[identify]: ../../crates/top-cart/src/identify.rs#L1245
[host events]: ../../crates/top-host-api/src/lib.rs#L311
[GuestLatch]: ../../crates/top-bus/src/guest.rs#L619
[A2600 session]: ../../crates/top-session/src/a2600/mod.rs#L861
[runtime]: ../../crates/top-runtime/src/session.rs#L967
[pacer]: ../../crates/top-runtime/src/pacing.rs#L222
[standalone IDs]: ../../crates/top-core/tests/standalone_ids.rs

## Consequences per implementation issue

- **#626 PLUMB.** Own the shared enums, append-only codecs, time profile, event/firmware and debug/runtime seams above. Keep the existing `u128` latch and assert capacity after appending the family IDs.
- **#631 MARIA1.** Implement the ordered, resumable charged-path cursor, double buffers, DLI/WSYNC and full-raster output in `top-maria`. Verify every fetch and emission phase against synthetic memory before board integration.
- **#638 SALLY.** Use #479's shared NMOS Sally core in `top-6502`, preserving all existing variants and their vector suites. Specify the board adapter through grant/effect/completion, with the speed and release schedule set by `top-core::a7800`.
- **#645 BOARD1.** Assemble `System<A7800>` in `top-core::a7800` with master-aware cart reads, flat mapping, the two BIOS overlays, RAM aliases, INPTCTRL, TIA/RIOT, bus residue and the free-running MARIA cut. Keep full DMA scheduling in #650.
- **#650 MARIA2.** Wire DMA ownership, DLI, WSYNC and dot-precision register effects in the core board. Batch only equivalent prefixes of the `top-maria` reference execution and cover all equal-edge witnesses and stop/restore equivalence.
- **#659 BOOT.** Exercise real hash-resolved stock BIOS through the core board, gating fixtures externally. Require positive NTSC entry, the negative fallback latch, PAL classification/built-in boot and typed missing BIOS.
- **#664 CART-ID.** Own the A78 parser, payload identity and immutable config in `top-cart`, and the host file/archive and firmware resolution in `top-content`. Cover full-payload BIN evidence, conflict/elective override, firmware and Monitor Cart classification, and preserve the typed unsupported configuration.
- **#669 CART1.** Create `top-a7800` for tier-1 mapper execution and introspection, moving the flat scheme out of #645. Keep select priority, bus master, IRQ routing and expansions in `top-core::a7800`, and send confirmed per-title battery saves through the session writer.
- **#689 SESSION.** Implement `A7800Session` and the state/replay, options, output, cheats, headless and benchmark contracts above. The board and schema own resumable machine state and the session owns publication, ending at the observed fallback latch until #731.
- **#731 2600.** Reuse `top-a2600` schemes and EEPROM plus the `top-tia` detector on the 7800 board clock and address map in `top-core`. Keep 2600 library ownership, route the explicit Hardware 7800 selection through the real BIOS, and verify replay across the short hand-off cut.
