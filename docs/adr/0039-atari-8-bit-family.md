<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0039 — Atari 8-bit computer family

- Status: Accepted. Amended 2026-12-27 for the cartridge OS (§5).
- Date: 2026-12-22
- Scope: [M-A8 #1805], [#1816]
- Inputs: [board], [PIA], [cartridge], [ANTIC], [GTIA], [POKEY], [oracles], [ADR-0036], [ADR-0005]

## Amendment (2026-12-27) — Cartridge OS (#1843)

The free OS anticipated by §7 is the project's own
[XEGS cartridge OS](../../crates/top-a8/src/open_os.rs), under MPL-2.0.
For §5, only a normal external cartridge start with no selected or detected
stock OS uses it. Keep explicit choices, pinned hashes and their errors.
The empty console, BASIC and built-in game still require stock firmware.
The test OS stays an explicit test-only input.

The replacement occupies the ordinary 16 KiB socket and runs on SALLY.
The mapped SHA-256 already participates in state identity. The session
records open provenance and refuses Hardcore, Ranked and Verify.

## Amendment (2026-12-23) — Atari XEGS, cartridge only

The owner's scope decision for [M-A8 #1805] keeps the Atari XEGS as a
console with a single external cartridge slot. The 400/800, XL and XE
computer profiles leave the product. The XEGS retains 64 KiB, NTSC/PAL,
PORTB ROM banking, self-test, the user-supplied OS, optional BASIC and
built-in game, detachable keyboard, Reset and console keys. Compatible
tier 1 ROM cartridges, joystick, paddles, trackball and the XG-1 stay
in scope, along with session features and CPU, video, audio, PIA and
memory debugging.

D3 and D4 now specify the XEGS with 64 KiB and keyboard detached by
default. D1 keeps Altirra and its manual as the reference. The disk-based
Atari800 and MAME recipes from the wider computer scope are retired.
Acid800 stays as an external oracle by hash. It ships as a disk and
executables, which the product does not load, so only a test harness may
place a standalone test in RAM. D7 (SIO), D8 (disk/tape loading), D10 (XEX) and D11 (writable
media) no longer apply. D9 keeps the XEGS firmware identified by hash.
A future test or free OS must serve the XEGS. A free BASIC implementation
is outside scope.

The corresponding computer-only provisions in §§1–3 and 5–8 below are
historical. All of §4 is superseded. This removes the 800 right slot and
split bus, 400/800 RNMI route, fixed keyboard connectors, extended RAM
profiles, SIO drives/cassette/printer, ATR/XFD/ATX/CAS/XEX and the XEX
loader, flash and tier 2 cartridges, RAM-Cart, R-Time 8, The!Cart,
mouse, CX85 and tablet. The 130XE split CPU/ANTIC bank window
leaves the MMU too, so both masters see one map. A retired CART
type produces `UnsupportedScheme` with its type ID. The Atari 5200 and
the shared arbiter and chip contracts retain their existing scope.

The `A8PC` machine tag remains reserved. The `A8C2` and `A8RT` rows
in `schemas/a8.lock` record retired attachment layouts and remain
append-only. This branch has a board and a synthetic composition test.
The real machine has no registered state or epoch here to advance.

Retired unknowns, with IDs reserved against reuse: U-3300–3302,
U-3304–3305, U-3320–3348, U-3353–3356, U-3358–3360 and U-3376–3377.
The ledger keeps their evidence. U-3303 remains relevant to XEGS PIA
input decay, and U-3375 still covers the trackball.

## Original decision (2026-12-22)

## 1. Composition and evidence

Use one library family and one static `System<A8>`. The board profile is
fixed at power-on and names the 400, 800, 600XL, 800XL, 65XE, 800XE, 130XE
or XEGS. Resolve fitted RAM, video standard, firmware and boot choices
independently. Default to NTSC 800XL, 64 KiB, BASIC off. Apply explicit
overrides before catalogue recommendations, then family defaults. For
video use an explicit selection, then a recognized filename region, then
the global preference (NTSC by default). Keep 1200XL and 1400XL/1450XLD
out of the family. Carry the resolved profile into all entry points.

Altirra 4.40 and its Hardware Reference Manual are the behaviour baseline.
Use the named Atari800 and MAME headless recipes for the observations they
qualify, and Acid800 1.2 by hash as an external oracle. Follow the published
specs with their confidence and divergence notes. Altirra launches only
at the owner's request. Evidence records exact ROM/media hashes, drive and
machine profiles, seed, clock, input and capture origin. Repository fixtures
contain project-authored programs and synthetic media. The Xformer OS-B
hash is distinct from stock OS-B and cannot qualify a stock NTSC 400/800
boot. [oracles] and its linked recipes specify the available inputs.

| Owner | Boundary |
| --- | --- |
| `top-machine-a8` | `System<A8>` assembly, composition, scheduler calls, execution/state adapters and observer wiring. It uses the public kernel API and owns the A8 system extension traits. The `top-systems` facade re-exports it as `a8`. |
| `top-a8` | Kernel-free motherboard units and wiring. Own `BoardProfile`, MMU/RAM, PIA wiring, input-level wiring, keyboard, physical SIO units, connectors and attachment graphs. Use `no_std`, workspace lints and forbid unsafe code. |
| `top-6502`, `top-antic`, `top-gtia`, `top-pokey`, `top-pia` | Own their respective registers, clocks, pipelines, pin state and state codecs. The assembly routes their pins. |
| `top-sio` | Own SIO wire levels and reduction, timed 8N1 primitives and pure media layouts. `top-a8` owns the independent drive/recorder/printer units which use these primitives. The assembly supplies the connector clock scale. |
| `top-cart::a8` | Own physical cartridge units, cartridge-edge signals and the resolver. A pass-through unit contains its downstream cartridge connector by value, boxed for recursive storage. |
| `top-content`, `top-session` | Resolve inputs and durable data before launch. The session owns admission, accepted events, staged output and confirmation. Host adapters own file I/O, pacing and final presentation. |

Connector dispatch is closed and static. The kernel-free assembly
in `top-a8` owns the root slots, using wire types from `top-sio` and
cartridge types from `top-cart` at their edges. Each unit owns its own mutable state and
exchanges signals through its connector. Units take a clock scale or
timestamped edges. They have no machine-model switch, host callback or
access to another unit's internal fields. An SIO drive stays attached
when its disk is ejected. A cartridge pass-through gate can block
downstream ROM windows while still routing /CCTL. Board-specific
restrictions such as the 800 right slot and XL/XE trigger wiring live at
the motherboard. PBI/ECI devices and a general plug-in ABI are outside this scope.

Declare the allowed dependencies of `top-a8` and `top-machine-a8` under
`[package.metadata.top-arch]` in their respective manifests. Keep A8 hooks
out of the shared scheduler, observer and central debugger traits. Debug
issues extend `top-host-api/src/debug/family/a8.rs` and use one non-generic
session observer with one Inspect instantiation. `Play` compiles out observation.

## 2. Clock, arbiter and cycle order

Use `DomainId::Md` with the exact selected rate. A time tagged Md still
belongs to the resolved machine's local clock. Passing it to a different
clock profile requires the normal time conversion.

| Interval | NTSC | PAL |
| --- | ---: | ---: |
| Ticks per second | 161,079,525 | 159,610,272 |
| Colour / POKEY half clock | 45 | 45 |
| SALLY slot / POKEY input clock | 90 | 90 |
| Scanline (114 slots) | 10,260 | 10,260 |
| Field | 2,688,120 (262 lines) | 3,201,120 (312 lines) |
| Field bound (field plus one line) | 2,698,380 | 3,211,380 |

The exclusive presentation cut is entrance to physical (248,0), frame
convention 1, with first cold cut at tick 2,544,480 from (0,0).
Predict from the current beam. Preserve the target across stops and a
reset that shifts the beam, report actual alignment, and repredict after
the interval. VBI status changes at (248,7). AN sync lines are 251–253
NTSC and 275–277 PAL, inclusive. Publish exact cadence as rate / field
ticks, independent of host pacing.

### Shared arbiter

#1817 owns private `top-core/src/atari8_bus/` and migration of the existing
5200 run loop after the conflicting 5200 cuts. The module takes a static
board trait and drives `Execution<'_, X>`. The trait supplies resource
table, fingerprint inputs, master IDs, time grid and domain, decode and
pin work. The module owns proposal/grant/hold, phase and completion order.
It imports neither family. Neither family imports the other.

5200 retains its resource table, SALLY master ID, local time constants,
fingerprint string, state chunk tags, order and versions, trace types,
observer/probe order and digests. New board hooks are silent no-ops on
5200. #1817 compares existing 5200 identity and trace goldens without
updating them, checks stop/resume and verifies exactly the existing 5200
scheduler instantiation count per entry point. The A8 differences are
board policy: PIA and SIO work, RNMI or hardware reset, dynamic mapping,
and bus retention by profile.

### A8 tie revision 1

Use A8-local integer ticks. For opening tick `g`, name `e = g+45`
and completion `g+90`. Process any earlier due deadlines before the
next edge. An exclusive target leaves work due exactly at that tick
pending. Retain the outstanding phase and proposal across the cut.

| Edge | Work in order |
| --- | --- |
| Every due timestamp | Integrate prior analogue levels through the timestamp, apply accepted host events in ordinal order, then settle any changed input drive. Use the same path for live, replay and resumed events. |
| `g` | Complete the prior SALLY cycle using its saved sample. Apply the ANTIC pre-CPU slot work, including any due RNMI and WSYNC release. Capture prior-slot phantom samples before the slot's addressed reads. Service special DMA and deliver ANTIC even AN, P/M and NMI to the receiving chips. Decide /HALT before RDY, using the latched grant for this slot. Clock POKEY's filter half and GTIA's even colour at their prescribed edge. |
| `e`, before MMIO | Service due SIO peripheral output edges and external PIA control input edges. Resolve SID and deliver it to POKEY before its whole-clock work. POKEY advances timers, serial, keyboard, pots and flags with the pre-access controls. The same work runs during refresh, HALT and WSYNC. |
| `e`, transaction | Effect a granted CPU bus transfer once, or complete a real playfield DMA read. Writes enter the owning chip before the odd AN/GTIA clock. For GTIA collision reads settle through the odd clock before returning data. Capture virtual DMA from the resolved slot sample after the CPU transfer, held RDY read or actual DMA/refresh sample. Use the existing ANTIC and GTIA latch deadlines. |
| `e`, after transaction | Publish changed PORTB mapping, C2 drives, cartridge claims and their board sense signals. Deliver final SOD and C2 to the SIO receiver phase. Settle any same-tick reply start or line release and deliver final SID to POKEY without clocking it again. Sample IRQ after all updates, and preserve ANTIC NMI edges even when halted. Publish new audio levels after closing integration on the old levels. |
| Other deadlines | Run due SIO and PIA events even outside the 45-tick edges. At these timestamps there is no CPU bus transfer or POKEY clock. Resolve pins immediately and carry their levels to the next chip sample. |

Use the [ANTIC] §§1 and 8–10 sequence and [ADR-0036] §§3–5 for chip
details including odd GTIA clock dependencies, status replacement and
SALLY NMI/IRQ sampling. Real DMA or refresh withholds reads, writes and
dummy cycles. RDY withholds reads on CPU slots only. A WSYNC-held read
supplies a stable peek for virtual DMA, then effects the addressed read
only on grant. A refresh has no selected address. A real ANTIC fetch
can update A8 bus retention and strobe a cartridge hotspot.

Board decode accepts `BusMaster::{Cpu,Antic}` with an address and access
direction. Follow the [board] region, PORTB and overlay tables for both
views. In the 130XE use one bank number and independent CPU/ANTIC
enables. Claim selected I/O even with OS off. Distinguish an undriven
access from a driven `$FF`, including on a CCTL read. Retain the main
byte and the 800's secondary I/O byte independently as specified by
the board. The 65XE and 800XE use the provisional floating-main-bus
profile in U-3301. An undriven refresh sample uses the main-bus value or its
pull-ups, with no change to either latch. The next bus access uses the
updated mapping. Peeks never change bus, mapper, IRQ or timing state.

## 3. PIA and input connectors

`Pia` takes the native RS select, emulated tick and external pin samples.
Provide an acknowledging read, a pure peek, a write, external control
edge update and level queries. Pins at the boundary carry data drive
mask and value per port, C2 drive `Release | Low | High`, external PA/PB
samples, CA1/CB1 and CA2/CB2 inputs, and the two IRQ assertions. The board
swaps A0 and A1 before passing RS1:RS0. Low offsets 0–3 are PORTA/DDRA,
PORTB/DDRB, PACTL, PBCTL. Only the PIA computes readback and history.
Compute mapping pull-ups from DDR and ORB even if a CPU input read
has decayed. The CPU IRQ combines asserted PIA A/B and POKEY IRQs. In
scope SIO leaves both C1 lines high. Synthetic fixtures may drive them.

Use the datasheet register semantics and the Altirra compatibility
choice of high C2 in both strobe modes. Preserve CA2 and CB2 mode-change
history independently. Use a seed-derived inclusive integer interval
at each floating-high release, in scanline pairs from U-3303. For the
contract use the ADR-0003 indexed word keyed by board PIA instance and
pin and indexed by its high-release count, modulo the range size. Count
only qualifying releases, start counts at zero on cold power, preserve
them on button reset, and save the chosen deadlines and counts. A low
release reads low at once and neither case can pull a mapping pin low.

| PIA boundary at `t` | External edge or write at `t−1` | At `t` | At `t+1` |
| --- | --- | --- | --- |
| Data read/ack, selected C1 or input C2 edge near it | Latch before read, clear at read | Edge latches first, then read clears that side before IRQ sample | Edge survives the read and can assert IRQ |
| Control read, selected edge | New flag visible | New flag visible, no ack | Read reports old flag |
| CR mode/polarity/enable write, physical edge nearby | Evaluate under old control; write recomputes IRQ | Edge sees old control; then apply write, including its independent mode-change flag/clear | Evaluate under new control |
| PB data read, high-release decay deadline | Decayed bit is 0 | Decayed bit is 0 | Not yet decayed at read |
| Memory access, PORTB/DDR change | New effective levels select the target | Decode uses levels before this transaction, or earlier ANTIC opening levels for an opening fetch. Publish changes after the strobe | Prior access unaffected |
| CPU IRQ sample, data ack or IRQ enable change | Carries updated pin to sample | Sample recomputed pin after access | Prior sample stays valid |

A controller port accepts a closed `ControllerDevice` variant (empty,
digital stick, paddle pair, later scoped types) and exposes four
active-low direction contacts, one active-low trigger and two pot
drives. The controller owns its physical response and held settings.
The board maps ports 1–2 to PA and ports 3–4 to PB where fitted, and
routes GTIA and POKEY lines per the board header. On two-port boards
ground unused POT4–7, independently of an empty fitted jack's open
input. The lower-numbered paddle button pulls Left low, and the higher pulls
Right low. For the digital launch interface, use an 8-bit position
mapped to nominal 1–228 slow ticks by `1 + round(227 × position / 255)`.
This is a calibrated POT position (minimum count first). The host
maps physical rotation and dead zones into that range. #1829 converts the count in Q16 slow ticks with the existing
[`top_pokey::PotInput::from_position`][pot input]. The board passes the
result to `Pokey::set_pot_inputs` before comparator work. POKEY continues to integrate and latch charge in fast and slow
modes. This mapping is a project calibration over the usable travel,
with physical variation described in the [board] controller note. No controller unit
needs to know which board receives the signals.

The keyboard connector supplies KR1/KR2 for a scan code, including diode-less
switch paths through both columns, and carries detachable panel presence.
POKEY owns scanning, debounce, KBCODE and Break IRQ. Store contacts,
Start/Select/Option and keyboard connection as guest levels. Character
and positional host mappings emit the same contact events. Route XEGS keyboard
presence to TRIG2 and the live external RD5 level to TRIG3 on XL/XE/XEGS.
Apply changed pins before a subsequent GTIA sample and use its ordinary
trigger latches.

On cold power install firmware, media, seed and boot inputs before vector
reads. Use SALLY for both CPU card timings. A 400/800 button press queues
qualified RNMI for strictly after the press at (248,7), with the c8 NMI
even with NMIEN clear. Button reset on XL/XE/XEGS resets CPU, ANTIC and
PIA, preserving RAM, POKEY, GTIA and cartridge. Resolve released C2 lines
at reset time. Attached SIO units continue independently. Power cycle
creates a fresh boot and is a distinct event from Reset.

## 4. SIO connector, devices and media

`SioPort` supplies absolute ticks and host drive levels `{sod, command,
motor}`, where the two controls are active low. Each attached unit
publishes `Release | PullLow` for DATA IN. Reduce these by wired AND
before delivering SID. Keep CLOCK IN, PROCEED and INTERRUPT high.
Never use a POKEY byte, IRQ or timer as a peripheral clock. Use deadline
scheduling in each independent unit. The reference profile expresses
durations in host slots (90 ticks) for both regions under U-3320.
Odd half-cell delays are exact multiples of 45 ticks. Derive time
from the received edge, with no rounding to the CPU grid. The SIO bus
only owns topology traversal, line resolution and dispatch. Each drive
owns its serial sampler/shifter, command/transfer buffers, drive address,
reply timing, PERCOM, head/angle/retries/weak state and mount generation,
and names the inserted disk by its manifest index. A disk is a separate
unit that owns its written contents, in or out of a drive.
The recorder owns its sample deadline and transport, the printer owns
its frame/capture state. None holds a board or session reference.

At a timestamp process already-scheduled transmitter/recorder edges
before the POKEY clock, then the granted CPU transfer. At the receiver
phase, observe post-clock/post-write SOD. Start a newly asserted
COMMAND collection before bytes due there, accept the sampled byte
before applying COMMAND negation, and then evaluate the ready frame.
Already busy drives follow the deaf/data-frame behaviour in the original SIO specification.
A response scheduled at this same tick begins in the final settle and
does not rerun POKEY's clock. Bus effects and device deadlines visible
at the same timestamp are serialized by phase, then by stable port path
for independent parallel units.

For framing, distinguish the final bit sample (8.5 cells after the
start edge), the end of the last data cell (9 cells), the rearm point
(9.5 cells), and the end of the stop cell (10 cells). Stage a sampled
byte at 8.5 and admit it to a command at 9. Use the end of byte 4's data
cell as `E` and `t0 = max(E, D)` for a complete command, where `D`
is COMMAND release. An XF551 compares `D < E`. Start ACK at `t0 + A`
and NAK at `max(E+Nf, D+Nc)`; the printer may start at `t0`.
Use the end of the stop cell of the inbound checksum byte for the
1530-cycle data ACK/NAK deadline. Rearm without validating the stop bit.
Publish no signal on wrong address, bad command checksum or an
frame decoded incorrectly because of bit rate, as specified by the
receiver profile. An
unsupported drive command gets a NAK. Unsupported printer commands
are silent. Keep these wire outcomes distinct from host errors.

| SIO boundary at `t` | Competing edge at `t−1` | At `t` | At `t+1` |
| --- | --- | --- | --- |
| Device RX data-bit sample, SOD change | New bit | Sample final SOD after POKEY clock and MMIO | Old bit |
| End of fifth command byte `E`, COMMAND release `D` | If bytes were collected while asserted, ordinary drive accepts late fifth at `E`. XF551 ignores it | Fifth admitted first, then release; both use `t0=E` | Fifth already collected; evaluate at `D` |
| Byte admission, COMMAND assertion on an idle unit | Byte admitted into new frame | Clear old buffer before admitting byte | Byte cannot enter new frame |
| Due reply or tape SID transition, POKEY sample | New SID | Scheduled drive/recorder edge visible before the chip sample | Old SID |
| CPU SKCTL RX enable, SID start | Edge sees prior mode | Scheduled start sees prior mode, MMIO-generated same-tick reply sees new mode after chip clock | Edge sees new mode |
| Tape sample, CPU MOTOR off | Releases SID, pending sample cancelled | Scheduled sample advances transport first; MMIO then stops movement and releases SID | Sample already consumed |
| Write search completes, disk ejected or replaced | Reject write with removed-media error | Accepted host event changes mount generation before search completes; reject | Complete against original mount, then replace |

Here `t±1` means an integer tick on either side of the named edge.
Also exercise adjacent eligible slots for CPU accesses. For the SKCTL
row the MMIO is at `t` and the SID edge is swept. The SIO same-tick
policy is a logical ordering choice (U-3331). A host transport event
at the sample tick takes effect before scheduled sample work. CPU MOTOR changes take effect after that work as shown in
the matrix. Cover split/restore
exactly on each boundary and on both sides, including saved falling
edge, last bit/byte, turnaround, stop sample and deadlines during DMA.

### Media and durable bytes

Use `top_sio::media` to return a typed `DiskImage`, `TapeImage` or
`XexProgram` from immutable bytes. Give a drive read-only geometry and
ordered sector copies (logical sector, physical copy index, angle,
density, physical size, stored bytes, active-low controller status and
optional weak offset). Keep status interpretation, selection, retries
and weak generation in the drive. CAS is an immutable logical level
stream. The transport advances one sample per 56 slots, with the
first sample one slot after starting. XEX produces ordered segments;
#1828 builds a deterministic virtual disk with the project's ca65 loader,
which runs via the stock OS, D1 and SIO and carries out the original media rules
30–31 in guest code. Record source and generated disk hashes and the
loader recipe/version and binary hash. No direct memory injection.
Record disk or tape availability in the session manifest.

Written contents belong to the disk, not to the drive. Give each writable
disk of the session manifest one media-backed block whose length is fixed
at launch, sized for the larger of its image and the largest format of the
fitted drives. Key the block by manifest index + 1, which limits a session
to 255 disks. Keep geometry, format generation and write protection as
per-disk scalars. Mount an image over 1,474,560 payload bytes, or a
write-protected one, read-only and without a block. A format that does not
fit the block ends in a drive error (U-3335). `DiskDelta` is only the host
form of those writes: compute it from the block to save or export, and
load it before power-on.

Writable tapes follow the same rule: each has its own fixed-size
media-backed block, keyed by manifest index + 1 on a path of its own, and
a savestate carries no CAS or delta bytes. The capacity is fixed at launch
to the larger of the source's length and 30 minutes of tape, and a source
over the limit of the recorder specification (quirk 52) is read-only.

Use a mutable `FlashDelta` per flash unit. A disk or flash write is
visible to the guest immediately at the emulated effect, and the session
stages dirty generations at cuts. A disk delta
records formatted geometry/base replacement and changed sectors or
physical copies in stable key order, including updated status. A flash
delta keys physical blocks by offset in the resolved chip geometry.
Bind both to original-image identity, delta format, geometry and
version. A disk mount generation changes on each replacement, even of
the same hash. A pending operation may update only its captured mount
generation. Eject retains any dirty working revision for the cut that
can confirm it. Base image bytes are immutable.

Session storage owns initial durable validation and the atomic sidecar
writer. Use committed retained-frame generations only, with an
idempotent retry token and compare-and-swap against the last stored
generation. Snapshot disk blocks, flash working deltas and their dirty frontier in memory.
On external load or rewind that diverges from already persisted data,
detach that store for the session and work privately. Forked output
never reaches unload flush. A failed sidecar write leaves its confirmed
generation pending for retry and surfaces a typed storage error, without
rolling back the emulated command. Printer capture is a raw payload +
orientation effect, also sent once on confirmation. Host text/glyph
rendering is presentation. Fast load is an unpaced host run while SIO
has a live transfer or tape MOTOR is asserted, subject to the same
claim gate as fast-forward. There is no SIO patch or drive CPU.

## 5. Cartridge, firmware and launch errors

A cartridge connector takes a real timestamped L/H or CCTL read/write
with address and data, exposes RD4/RD5 and returns a driven-bit mask
and value for a read. Resolve an unclaimed bit from the host bus.
Keep a pure inspection path. Select the transaction using the claims
before the strobe and publish updated claims afterward. A real read
can change a latch even if it supplies zero driven bits. Pass all
decoded CCTL accesses through the slot even when neither ROM window
is selected. An SDX cartridge owns its downstream connector and gates
the child's L/H selects per [cartridge] note 5. Preserve downstream CCTL
delivery independent of those enables. Use a separately resolved
mount path for each physical slot/child. The 800 right slot is the
lower-window connector and cannot drive H. When both slots respond in L
or to a read in CCTL, the primary left slot has priority over the right,
consistent with Altirra's cartridge layers. CCTL write strobes reach
both slots subject to each unit's connector gating. Carry distinct initial
latches and pending flash/RTC state per unit. A cartridge retains its
state over motherboard Reset.

The resolver returns resolved scheme, original envelope-stripped payload,
payload digests, geometry, target slot constraints and provenance.
Use explicit size-valid choice, exact payload hash with concrete scheme,
validated CART envelope, then unambiguous heuristic. Keep one shared
16-byte envelope parser with the existing 5200 acceptance and failure
behaviour. A malformed header has no evidentiary value even when an
explicit choice or the payload hash resolves its payload. The board
gets already resolved content, and scan, desktop and headless use the
same resolver and family detection. Route recognized 5200 CART IDs to
5200. Register current-generation A8 formats as in the media header,
and reject PRO/DCM/SCP and flux images explicitly. For a raw image shared
by several families, carry typed candidates instead of selecting A8
from size alone.

Resolve firmware roles for OS, BASIC and XEGS built-in game by known
hash/size and profile. Accept standalone XEGS slices or the recognized
combined image, normalizing to the mapped slices. Require the OS for
every normal launch and the BASIC/game image when its boot choice is
selected. Launch executes real firmware. The project test OS is an
explicit test-only role. Set BASIC-off through the boot Option input,
not by suppressing subsequent MMU writes. Boot input samples otherwise
follow the model's firmware behaviour.

Contract names below denote typed variants with diagnostic fields. Keep
the original media/firmware parsing cause when translating to launch
errors, and keep a failed validation atomic.

| Layer | Result or error |
| --- | --- |
| Profile / connector | `UnsupportedModel`, `InvalidRamProfile`, `WrongConnector`, `DuplicateDeviceAddress`, `UnsupportedDevice`; identify the profile or physical path involved. |
| Firmware | `MissingFirmware { role }`, `WrongFirmwareSize`, `UnrecognizedFirmware`, `IncompatibleFirmware`; include actual hash/length and expected role/profile as available. |
| Cartridge | `UnsupportedScheme { type_id }`, `InvalidOverride`, `InvalidPayloadSize`, `AmbiguousScheme { candidates }`, `AmbiguousFamily { candidates }`; retain header diagnostics and candidate scheme IDs. |
| Media | `UnsupportedExtension { extension }` for explicitly excluded formats. Preserve the media parser's typed variants including `Truncated`, `Unrecognised` and `NotAtariExecutable`. Distinguish supported media awaiting a later implementation from a malformed image. |
| Mount, state and persistence | `WrongMediaKind`, `DeltaIdentityMismatch`, malformed delta, codec/report error, `StoreConflict` or I/O error. Runtime write protect and no disk are guest wire results. |
| Session | Bad timestamp/domain, bad port/event payload, media outside manifest, or operation refused with claim and reason. Validation precedes enqueue. |

## 6. State, identity and confirmed output

Use a distinct machine tag `A8PC`, behaviour epoch 1 and tie revision 1
at the first registered layout. Append versions and codecs with each
implementing cut. Board/unit actor paths are stable physical paths,
with port IDs and child indices. Never derive paths from incidental
allocation, active-bank number or list traversal order. Use
`schemas/a8.lock` for assembly and attachment layout, `schemas/shared.lock`
for shared component types, and a dedicated A8 identity integration
test. Coordinate common lock rows with their sole registration owner
in §8. An incompatible behaviour change advances epoch. Preserve
sibling identities, including during arbiter extraction.

| Layer | State and identity |
| --- | --- |
| Cold identity | Resolved physical profile, fitted RAM and standard/rate, ordered connector paths and device models, independently resolved cartridge schemes, normalized mapped firmware and media digests, geometry, write protection, virtual disk loader identity, audio profile, boot inputs/policy, seed and initial durable digest, and each tape's capacity, format and initial revision. Use SHA-1 for external inventories and SHA-256 contents in canonical identity. Stable identity uses digests of the resolved mapped firmware slices and cartridge payloads before transforms; record envelope and source provenance separately. |
| Mutable state | Board and chip clocks, CPU proposal/grant/effect/completion, memory, retained bus bytes, pending pin updates and input cursor, ANTIC beam and partially completed slot, GTIA pipelines and half-clock output frontier, POKEY serial/charge/scan/audio state, PIA flags/history/decay, downstream cart latches and clocks, SIO lines, device deadlines/receivers/transport/mechanics, disk mount generation, per-disk scalars and written-content blocks, and flash working deltas. Writable tapes follow the disk rule, with per-tape scalars and written-content blocks. A savestate never carries `DiskDelta` or CAS bytes. A mounted image reference is state after launch and must resolve by hash in the manifest. |
| Slot / positional / file | Same-instance stamped slots and positional geometry preserve exact mid-cycle continuation. The chunked file names versions and paths, matches the boot fingerprint and resolves current mounted immutable media by manifest digest. Validate identity, domain, geometry, block sizes/checksums, deadlines, continuation and referenced media, and that no two drives name the same disk, before swapping any live state. User saves are at field cuts; internal codecs still support mid-transfer continuation. |
| Session | Keep accepted event order, staged output/receipt cursors, tracing, confirmations and persisted generation bookkeeping. Store pending guest event application in the checkpoint or reconstruct it from the sealed journal and cursor. Wall time, file paths, host bindings, palette, display and storage handles are outside machine identity and state. |

Default to ADR-0003's `Seeded` profile and `0x546F7765724F6650`.
Use indexed fill for undefined RAM and bus retention, applying defined
chip resets afterward. Ensure the initial RAM cannot match the XL/XE
warm-start signature, by clearing its first signature byte at cold
power. Use the full seed modulo revolution length for initial spindle
angle and the low 32 bits for the persistent weak register (substitute
1 if the truncated seed is zero). The recorder starts rewound in play.
Record and match initial clock configuration for a cartridge RTC.
Fixed default, host-generated and user-selected seeds all enter identity
with their actual values. No autonomous source of host time or entropy
enters execution.

Use ADR-0036's native ANTIC to GTIA handoff and packed two-luma colour
word with a distinct `A8Gtia` SourceId. Preserve odd-clock lookahead and
publish each 45-tick word once at its origin, only when both half starts
are before the exclusive stop and the word is resolved. Preserve cut
alignment and reject incomplete canonical spans. Use PAL/NTSC crop and
line chroma presentation above the native word stream. Use one POKEY
and the board CONSOL speaker source before fixed-point board coupling
and 48 kHz mono-to-stereo resampling. Use the 5200 provisional speaker
step (+2,048 when the latch bit is set) and its integer audio path as
the first A8 audio profile. Bind that profile in identity. Save audio
integral, phase/remainder and held levels. Compare native raster,
PCM, state, bus/SIO and staged effects across continuous, split,
restored and debugger-stopped runs.

## 7. Integrity per claim

Use `NativeSession<A8>` and the ADR-0005 §10 dispatch gate. Check every
event/operation when dispatched, including queued events and stale
authority. Record accepted emulated tick and ordinal in a versioned
guest event format. Record media and firmware digests and provenance,
resolved profile, boot seed, initial durable/state digests, build,
epoch, schema, cut convention and input source. Verify from a clean
boot or reproducible checkpoint. Keep local playback available
outside a claim. This family adds no A8-specific netplay or achievements.

| Condition | Hardcore | Ranked | Verify |
| --- | --- | --- | --- |
| Stock firmware for selected roles | Eligible subject to external approval | Eligible if peer manifest agrees | Admit pinned recognized stock roles |
| Test firmware, open OS or modified OS | Refuse | Refuse | Refuse in v1 |
| Known cartridge hash/scheme or catalogued disk/tape with pinned mount profile | Eligible subject to external approval | Eligible with exact match | Admit exact pinned identity and provenance |
| Header, heuristic or explicit cart resolution, uncatalogued disk/tape | Refuse | Refuse | Admit concrete resolved identity and provenance if replay resolves identically |
| XEX virtual disk | Refuse in v1 | Refuse in v1 | Admit pinned input, virtual disk, loader and recipe identity |
| Fixed default or host-drawn seed | Admit and record actual value and origin | Admit, record and match | Use the recorded value and origin |
| User-chosen seed | Refuse | Refuse | Admit recorded value and origin |
| Run-ahead / preemptive frames | Off until E10.1 approves the driver | Off in A8 v1; driver-private rollback only if a ranked driver is admitted | Off; verify the sealed execution |
| Inputs, Reset and manifest-bound media/port changes | Accepted local guest events only | Local and confirmed peer events only, when supported | Sealed movie events only |
| Pace | Pace bound, rate-limited pause, fast load only if claim permits fast-forward | Pace bound, protocol pause, refuse unpaced fast load | Unpaced replay permitted; identical emulated timing |
| Palette, artifacting, PAL line mixing, crop, host mapping | Admit final presentation | Admit final presentation | Admit, compare native stream and sealed guest events |
| Cheats, debug mutation, informed presentation, public load/rewind | Refuse | Refuse | Refuse, including migrated or tainted checkpoints |
| Debug attachment | Explicit exit before attaching | Explicit exit before attaching | Trace-only Inspect may follow sealed events |

Eligibility does not activate a claim by itself. Refuse atomically with
a reason. Claim admission has no meaning unless the host has the
appropriate approved driver, which this epic does not add for Ranked
or Hardcore. Exit ends the epoch before granting disallowed capabilities.
Re-entry after taint requires cold power from clean inputs. Private
recovery accepts only same-epoch, same-identity internal slots from an
admitted driver. Confirm output, transcript, printer capture and storage
once per retained cut/ordinal. Speculative passes may supply disposable
presentation outside restricted claims, with no external effects.

## 8. File ownership and implementation gates

Paths here are ownership reservations for the parallel cuts. Start
integration by merging the public declarations from the owning cut.
The header corrections in #1816 form the baseline. Coordinate later
changes to a declaration with its owner. #1818 owns
shared registration files (including workspace manifest and arch lint);
feature cuts add their local modules under the declared roots. #1820
owns the assembly schedule and adds device call sites after the owning
interface lands. Parallel feature cuts supply methods on their types
and tests in separate files. Common schema locks take append-only rows
in serialized merges.

| Issue | Files to own | Evidence |
| --- | --- | --- |
| #1817 | `top-core/src/atari8_bus/**`, 5200 arbiter integration | 5200 traces/state/IDs and scheduler budget unchanged |
| #1818 | Workspace and crate registration, `tools/arch_lint.py`, `top-a8/Cargo.toml`, `top-a8/src/lib.rs`, host API input declarations in `top-host-api/src/a8.rs` and registrations, `top-content/src/{identify,firmware}.rs` and `firmware/a8.rs`, `top-cart/src/identify.rs`, shared machine/source ID registrations | Existing wire IDs unchanged, one library entry and typed format/firmware errors |
| #1819 | `top-pia/**`, PIA rows of shared schema | Native PIA vectors, mode/decay ties, restore at each phase |
| #1820 | `top-machine-a8/src/{lib,run,state}.rs`, `top-a8/src/{board,mmu,pia_wiring,profile}.rs`, family lock baseline, `top-systems/tests/standalone_ids/a8.rs` and its module registration, `top-machine-a8/tests/banking.rs`, `testroms/a8/banking/**` | Real XL/XE boot, synthetic CPU/ANTIC banking, mid-cycle restore |
| #1821 | `top-a8/src/{keyboard,console}.rs`, `top-runtime/src/input/a8/keyboard.rs`, `top-machine-a8/tests/keyboard.rs`, `testroms/a8/keyboard/**` | Contact graph, typing, Break, console keys and qualified reset inputs |
| #1822 | `top-a8/src/early_board.rs` and `xegs.rs`, `top-machine-a8/tests/{early_board,xegs}.rs` | Separate 800 I/O latch, four ports/right slot, RNMI, XEGS sense and missing ROM |
| #1823 | `top-a8/src/timing.rs`, `top-machine-a8/src/{output,video}.rs`, `top-session/src/a8/{present,palette}.rs`, `top-machine-a8/tests/pal.rs` | Fixed geometry, register and VCOUNT witnesses, native vs PAL presentation comparison |
| #1824 | `top-cart/src/a8/**`, shared CART envelope and 5200 resolver extraction, `top-machine-a8/tests/cartridge.rs` | Resolver precedence and 5200 dispatch, tier 1 strobes, pure peeks, SDX downstream |
| #1825 | `top-sio/src/{lib,bus,media,delta}.rs` and bus/ATR/XFD fixtures, `top-a8/src/{sio_port,drive}.rs` and drive fixtures, `top-machine-a8/tests/sio.rs`, `testroms/a8/sio/**`. Move the drive-specific specification notes with the drive. | SIO tie matrix, command/mechanics vectors, expanded disk geometry and immutable base |
| #1829 | `top-a8/src/controller.rs`, `top-runtime/src/input/a8/controller.rs`, `top-machine-a8/tests/controllers.rs` | Direction wiring, trigger and timed POT scan |
| #1830 | `top-session/src/a8/mod.rs` and session state/event/confirmation modules, `top-runtime/src/{input,launch}/a8.rs` and their root registrations, `tools/top-run/src/a8.rs` and command registration | Refusal table, boot identity and sidecar confirmation under rollback/stops |
| #1826 | `top-sio/src/media/atx.rs` and ATX fixtures, protected-sector drive extensions | Weak-byte, long and duplicate cases by hash |
| #1827 | `top-a8/src/recorder.rs`, `top-sio/src/media/cas.rs` and CAS fixtures | Timed SID, motor and transport replay |
| #1828 | `top-sio/src/media/xex.rs`, `firmware/a8-xex-loader/**` and virtual disk builder | Guest load/INIT/RUN traces and loader identity |
| #1836 | `top-a8/src/printer.rs` and the later drive profiles, recorder write extensions and `top-sio/src/media/cas.rs` PWM support after #1827 | High-speed SIO and confirmed device effects |
| #1832, #1834–#1835, #1837–#1843 | Desktop launch and product UI, expansion profiles and device-specific modules, family debugger extensions and open OS in their respective cuts | Preserve connector contracts and append new state/identity layouts |

#1833 runs the focused gates and general check, including complete
frame/audio/SIO/delta comparison and the #1830 active-SIO throughput
bench targeting 10× native speed on one core. Generated goldens come
from a verified run. Synthetic ties distinguish a real CPU transfer
from an injected register access. Keep behaviour choices tracked within
U-3300–3379, as reserved by D12, and reuse existing chip unknowns where
they already cover the question.

[M-A8 #1805]: https://github.com/Tower-of-Power/topemu/issues/1805
[#1816]: https://github.com/Tower-of-Power/topemu/issues/1816
[board]: ../../crates/top-machine-a8/src/lib.rs
[PIA]: ../../crates/top-pia/src/lib.rs
[cartridge]: ../../crates/top-cart/src/a8/mod.rs
[ANTIC]: ../../crates/top-antic/src/lib.rs
[GTIA]: ../../crates/top-gtia/src/lib.rs
[POKEY]: ../../crates/top-pokey/src/lib.rs
[pot input]: ../../crates/top-pokey/src/input.rs#L130
[oracles]: ../../corpus/oracles/A8.md
[ADR-0036]: 0036-atari-5200-family.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
