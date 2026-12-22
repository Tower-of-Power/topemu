<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0036 — Atari 5200 family

- Status: Accepted
- Date: 2026-12-21
- Scope: NTSC Atari 5200, [M-A52 #438] and [architecture #473]
- Inputs: [SALLY], [ANTIC], [GTIA], [POKEY], [board], [cartridge] and [oracles]

## 1. Composition and evidence

Use one static `System<A5200>` in `top_core::a5200`. It owns RAM, board
decode, the cartridge bus, the scheduler, cross-chip routing and the
machine snapshot. Recent sibling families keep composition in
`top-core`. [Atari 2600] moved standalone mappers and EEPROM to
`top-a2600`, and [Neo Geo Pocket] gave its calendar and timebase a
separate crate. The 5200's reusable chips and cartridge resolver already
have independent homes. The remaining machine logic is board wiring,
so it stays with the merged board spec in `top-core`.

| Owner | Contract |
| --- | --- |
| `top-6502` | SALLY profile on the frozen cycle bus. NMOS decimal and illegal ops, independent RDY and /HALT, interrupt detection and entry. |
| `top-antic` | Beam, display list, DMA slots, playfield and P/M data, RDY, DLI/VBI and refresh requests. |
| `top-gtia` | Code decoding, object latches, priority, collisions, trigger inputs and CONSOL latch. |
| `top-pokey` | Registers, timers, IRQ, scan counter and comparators, pot charge and count, serial, DAC and native edge times. Implementation is assigned to [M-A78 #673]. |
| `top-core::a5200` | Sole bus arbiter, routes ANTIC to GTIA and ANTIC/POKEY pins to SALLY, owns mapper devices and turns controller input and CONSOL into board signals. |
| `top-cart::a5200`, `top-content`, `top-session` | Pure cartridge resolution, firmware/media loading and a native session adapter. Host I/O and product policy resolve outside the board. |

The chip crates use foundation types and have no cross-chip dependencies.
Their interfaces name chip signals and configurable clocks/pins. The
5200 decode, controller selector, console speaker and expansion wiring
belong to the board. There is no PIA, `$D5xx` control page or attached
SIO device. Keep ANTIC LP and RNMI inactive. Drive idle-high SID and
supply no external serial clock edges. Internal POKEY serial timing
continues to produce its flags.

The baseline is Altirra 4.40 in stock NTSC 5200 mode, with the selected
BIOS by hash, native clock, ordinary DMA, accurate pots and **Allow NMI
blocking** enabled per [SALLY] point 5. Use Atari800 and MAME `a5200`
as comparisons, with revisions and limits in [oracles]. The qualified
MAME snapshots cover reset PC/VCOUNT, a two-colour mode E fixture,
mono PCM and port 1 input. They do not establish cycle ownership, a
complete native GTIA raster, chip-internal audio or multiport routing.
Use the named Acid5200/timing substitutes for those ANTIC cases and
the published AN waveform for the specific hires transition it covers.
Record BIOS/cart hashes, model, input, crop and capture origin. Research
runs the reference tools. Implementation uses these texts and normalized
expectations under the [clean-room policy].

## 2. Clock grid and field cut

Use local NTSC time on `DomainId::Md` at 161,079,525 ticks per second,
the [Atari 2600] NTSC rate. Reuse its integer grid with the 5200's
own static composition and machine identity.

| Interval | Md ticks | Ratio |
| --- | ---: | --- |
| Colour clock | 45 | 1 of 228 per line |
| SALLY slot / POKEY input clock | 90 | 2 colour clocks |
| Scanline | 10,260 | 114 slots |
| Field | 2,688,120 | 262 lines |
| `FIELD_MAX` | 2,698,380 | Field plus one line |

[ANTIC] §§1 and 8 confirm the presentation edge at entry to **(248,0)**.
The cut is exclusive and uses `frame_cut = 1` under [ADR-0005] §2.1.
At cold beam origin (0,0) the first cut is tick 2,544,480 and the first
interval starts partway through a field. In steady state each complete
interval begins with lines 248–261 and wraps through lines 0–247. VCOUNT
can change before the cut and VBI becomes pending later, at (248,7).
Neither NMIEN nor DMACTL affects `predict_field`. The hires blanking
exception continues in the new field without moving its boundary. Mark
aligned only when both ends are at the prescribed raster edge.

Use `NativeSession<A5200>` with an Atari adapter following the [SMS
precedent]. It keeps the original prediction and sink cursors across a
debugger stop, and installs inputs stamped at the cut before the next
slot. The session reports progressive NTSC at exactly
`3_579_545 / 59_736` Hz (about 59.92274 Hz) and 48 kHz audio. A field
prediction uses the beam origin at run start. If a scheduled host reset
shifts the beam during that run, preserve the target, report actual
alignment and predict again from the new beam afterward.

## 3. Bus ownership and tie order, revision 1

Use the [board] decode and [cartridge] output enables. Copy the full
GTIA and POKEY mirror apertures and lower BIOS mirror from board notes
1–2. Driven CPU accesses, including dummies and writes to ROM, update
the retained CPU bus byte. Reads from undriven addresses return that
byte. Use a separate per-slot driven value for actual ANTIC reads and
virtual sampling. ANTIC fetches update the most recent shared-bus sample
used for phantom/virtual DMA. They do not replace the retained CPU byte
used by an undriven CPU read (U-1945). Refresh consumes a whole slot and
uses the floating bus sample without driving a byte or exposing a CPU
address (U-1908). Keep peeks free of strobes, bus updates and mapper
switches.

Keep a 114-slot table fast path keyed by the line class, row and
first-scan/IR state, width, effective coarse scroll and DMA/operand
conditions. The active slot samples the [ANTIC] latches before CPU
writes. Live DMACTL, HSCROL[3:1], IR/row and residual phase changes rebuild
only the unexecuted suffix. Capture old start/stop edges at the §6
deadlines, including skipped edges, c113 missile carry and one pending
refresh with its original deadline. HSCROL[0] moves the display by one
colour clock without rescheduling transfers. Evaluate special enables
and address latches in their own phases. Preserve the committed prefix,
pointers, buffer, clock phase and served refresh count. Run abnormal
slots and real-read collisions as in [ANTIC] §6.

Let `g` be the opening edge of ANTIC slot `c` and `e = g + 45`. A
granted CPU cycle costs 90 ticks. Use `e` for its bus effect and pin
sample and `g+90` for completion. These offsets are a board modeling
choice to preserve the published cycle and write relationships
while electrical setup and hold remain unresolved (U-1900, U-1911).
An event at an exclusive stop remains due. Resume with the saved grant,
occupied interval, byte/line sample and effect/finish markers.

| Edge and phase | Order of work |
| --- | --- |
| `g`, inputs and previous completion | Apply accepted host events in order. Complete the previous SALLY cycle using its saved sample before proposing the next. Host changes to pot drive take effect after charge has been integrated to their timestamp using the old drive. |
| `g`, ANTIC pre-CPU | Enter the raster slot, apply due ANTIC latches and release WSYNC RDY when due. Decide real ownership. Read special DMA where [ANTIC] §§1 and 5 place it, taking preceding-slot phantom samples before the new transaction. Route NMI edges to SALLY at the prescribed ANTIC slot, including during /HALT. Process the even GTIA clock with its due effects and code. Service due POKEY half-clock audio edges. |
| `g`, grant or hold | Real DMA/refresh asserts /HALT and withholds every SALLY transfer, including writes. RDY low withholds only reads on CPU-owned slots. Retain the same proposal, address and data on either hold. /HALT wins when both are asserted. |
| `e`, devices before the CPU transfer | Apply any host events at `e`. Advance the scheduled POKEY input-clock work using the controls effective before the CPU bus access: timer/serial events, KR2 then KR1 when due, pot/comparator/count events and IRQST publication. |
| `e`, bus and GTIA odd clock | Commit the granted CPU write or capture the read exactly once. Apply immediate chip writes and enqueue delayed ones. Process GTIA's odd clock with effects due there. For a GTIA collision read, settle collisions through that odd clock first, then capture the byte. The result uses already shifting playfield data and cannot feed back into those same collision clocks. Real playfield fetches service their reserved slots here, and virtual playfield observes the resolved slot value after the granted transfer, held RDY data or the actual DMA/refresh sample. |
| `e`, pins and audio | After the CPU access, sample the recomputed POKEY /IRQ level and ANTIC NMI for SALLY. SALLY owns recognition, including NMI edges during /HALT and the IRQ/BRK cycle 5 discard. RDY wait clocks still provide pin samples. Close audio integration through the edge using the old level and publish the new level after all due writes/edges. Service POKEY half-clock audio edges at their own timestamps, independent of CPU ownership. |

ANTIC P/M deliveries carry one slot (missiles or a player number), the
sampled byte and line parity. GTIA tests GRACTL/VDELAY at that slot and
loads at `2c+3` if enabled. A same-slot CPU write cannot change a real
DMA decision. A CPU write coincident with an already latched phantom
slot is too late to cancel its load. ANTIC's pre-CPU phase selects the
sample and GTIA's effect pipeline keeps its original coordinate.

WSYNC begins with the grace slot in [ANTIC] §8, then holds RDY on reads
until the scheduled c105. If DMA owns the grace slot, it uses that slot.
At c105 release RDY before /HALT arbitration. The held read can drive a
stable byte for virtual DMA without repeated side-effectful strobes:
take a non-destructive sample on the first CPU-owned held slot, retain
it across DMA and capture the actual addressed read when granted.
This reconciles SALLY's repeated driven read with [ANTIC] §8 and
[U-1910]. For a halted CPU, retain an NMI edge even if the pulse ends
inside the halt, while /IRQ is only the level seen on sampled clocks.

ANTIC uses the c7 status replacement and NMIEN sample even beside a
CPU strobe. The new status wins against same-slot NMIRES. A c7 NMIEN
enable can still make the c9 pulse from the c8 sample. A c7 disable
cannot retract a pulse qualified by the c7 pre-write sample. These
are [ANTIC] §8 and U-1905. POKEY uses event-before-MMIO for IRQEN and pot
latches ([POKEY] notes 7 and 9). A same-edge IRQST read sees a completed
event, and a same-edge IRQEN clear can release the pin before SALLY's
sample. A POT read observes the stable old-scan latch when a crossing
ties it. A POTGO strobe starts the new scan after that edge. Keep
POKEY's distinct stable crossing and transient tracking read rules.

Treat the following as mandatory t−1/t/t+1 matrices in the indicated
cuts. Here the offsets are one board slot for cycle-labelled tests.
Also split at the exact integer edge and a tick on either side. Use
synthetic injected writes only to isolate a comparator obscured by DMA,
and record that distinction in the fixture.

| Tie | t−1 | t | t+1 |
| --- | --- | --- | --- |
| CPU write at a real ANTIC/refresh slot (#483/#488) | Commits before ownership if free | Held, then committed once on the next grant | Later write cannot affect the slot |
| CPU write at a virtual slot (#488) | Latched controls may affect the slot | Virtual data can see the granted write byte | Prior result intact |
| WSYNC strobe at c104 (#488) | c103 strobe releases this line | c104 strobe schedules next line | c105 strobe also schedules next line |
| WSYNC release at c105 (#488) | RDY can still hold the pending read | RDY rises before ownership. DMA can still withhold the transfer | Pending read runs once if free, even if DMA took c105 |
| NMIEN and NMIRES around c7 (#488) | Enabling at c6 yields pulse c8 | Enable at c7 yields c9, status wins over NMIRES | Enable at c8 misses the pulse, NMIRES clears status independently |
| SALLY NMI inside DMA and beside IRQ entry (#479/#483) | Pending edge can redirect before the cycle 5 window | An edge first sampled on status push drops if IRQ vector selected | Edge sampled after the push is pending for after handler instruction |
| POKEY timer event vs IRQEN (#496) | Enable before the event qualifies it | Enable after a disabled event misses it, disable clears a latched event before CPU sample | A later disable clears after the earlier visible flag/sample |
| Pot crossing vs POTGO and pot-drive changes (#496/#502) | New drive can affect crossing, earlier POTGO advances the new scan | Scheduled crossing and POT read see the stable count. Same-slot CPU write changes the following scan/charge progression | Earlier result and accumulated charge survive |
| Key scan vs host input and CPU CONSOL write (#502) | Sees new selection or pin | Host pin change participates before sample, CPU mux change after sample | Previous sample stands |

## 4. ANTIC to GTIA and native video

Freeze the handoff in GTIA beam coordinates. ANTIC supplies two ordered
3-bit code values per machine cycle at `x=2c,2c+1`. Its decode owns
scroll, blanking, shifter phase and aperture. GTIA owns interpretation
and the odd/even pairing rules of its header. The board can pass plain
values or foundation types without either chip importing the other.

| ANTIC output | Code |
| --- | --- |
| Active backdrop or outside the active playfield within displayable raster | 0 |
| Vertical sync | 1 |
| Blanked clock selecting low resolution | 2 |
| Blanked clock selecting high resolution | 3 |
| Low resolution, PF0 through PF3 | 4 through 7 |
| High resolution, two serialized bits, left first | `4 + 2*left + right` |

For modes 2, 3 and F, forward raw bits, including the pair `00` as code
4 within a hires playfield. That is distinct from border code 0. The
last blank before the display window supplies the resolution qualifier.
Use [ANTIC] §4 for data decode and clipping, then [GTIA] notes 15–24 for
latched resolution, mode changes and pairing on fixed beam coordinates.
The general vertical-blank rule in the GTIA interface yields to its note
17 and [ANTIC] §4 when a hires line runs across line 248. Pass the
resulting active codes and allow collisions inside the GTIA window.
Suppress real visible playfield DMA there and keep nominal sync and
beam timing. U-1913 and U-1930 track the physical sync disturbance.
The logical stream is compared in beam order. A physical AN capture
may use a different encoding or origin.

The PLUMB cut (#476) registers machine and A/V identities after this
ADR. Allocate `A5200Gtia` at the next free `SourceId` in that cut.
Send one `PixelCode` per colour clock, at period **45** in
`FrameSink`. Layout under this source is bits 0–3 left luma, 4–7
right luma, 8–11 shared hue, bit 18 blank, bit 19 vertical sync, bits
24–30 source, with the remaining bits zero. Blank has zero colour and
sync implies blank. Driven black has clear blank and sync bits. The
line carries its physical raster number and origin. Retain ordered
native words under [ADR-0005] and [ADR-0030], with the span encoding
from [ADR-0031]. RGB conversion, aperture crop, palette and NTSC
artifacting operate on the two timed halves in presentation. There is
no RGB fallback in canonical evidence.

For a clock starting at `T`, the samples begin at `T` and
`T+45/2`. At an integer exclusive stop `S` a half is available in
time when its start is strictly before `S` (compare on a doubled grid).
For example `T+22` includes the left and `T+23` includes both.
Save an unpublished clock and its latched inputs or resolved halves
until both starts precede the stop and any data dependency has arrived.
Publish the pair once at its original `T`, even if it is drained by a
later run in the same field. Preserve pending clock context and the
output frontier across stops and restores. In modes 9/11 consume the
two supplied AN codes as needed, and for entry to mode 9 retain the
odd clock's priority/colour/write context until the next even AN input
arrives (note 24). Collisions and bus readback do not wait for that
lookahead. An exclusive stop never advances a future hardware edge to
resolve a pixel. At a full field cut the preceding line ends in blank
clocks with no unresolved colour dependency. Overflow or gaps mark
the capture incomplete and prevent a canonical field digest.

#491 must compare split, restored and unsplit fields with distinct
lumas, odd HSCROL, mid-line register writes and off-to-9 lookahead.
Cut before/after each half start and on either side of the next cycle's
first code. Compare the packed stream, collision reads, no duplicate
or missing words, and the presented artifact pattern. Presentation
changes leave canonical video evidence unchanged.

## 5. POKEY and board audio

Use a single POKEY from [M-A78 #673]. The shared interface needs:
side-effect-correct register access and side-effect-free inspection,
advancement to the next scheduled whole/half-clock edge, active-low
IRQ readout after events and writes, keyboard scan code and KR1/KR2
sense at the tap, timestamped pot rates (including open/ground) and
the chip's eight charge/comparator/latch states. POKEY owns POTGO,
timeout and ALLPOT and exposes integer mixed pin level plus four DAC
stems for inspection. Keep the two slow phases, timer and noise
pipelines, keyboard/serial state and audio events restorable. The
board supplies live pin values and idle serial inputs, including
through DMA or WSYNC. A register-only interface or a once-per-frame
sample of pots/keys is insufficient. Coordinate the missing interface
in #673 and consume it in #496/#502.

Use the POKEY pin mix, board coupling and the shared integer
`top-audio` resampling path. A POKEY native half clock is 45 ticks.
Resample to 48 kHz signed PCM with exact rational phase from the local
tick rate, then duplicate mono into left/right. A sample ending at a
level transition integrates the old level up to the edge. Save the
held levels, pending edges, coupling state and sample index/remainder.
Output buffers and effects follow the session's exclusive intervals
and confirmation rules. Compare chip-level and board-mixed evidence
separately as in [oracles].

Follow Altirra on CONSOL bit 3 despite the service-manual pin list
and MAME (U-1926). Keep it as one additive source in the **board**
audio path before coupling/resampling, with a single fixed gain in
the board audio profile. Use 0 and +2,048 in the signed pin mix's
16-bit units as the provisional model gain. Document the gain as a
TopEmu approximation. Start the effective board source at zero,
then apply the written latch bit on the same board update as the
selector and pot supply. Do not feed it into POKEY or add a user
toggle. A future hardware result can remove the term with an audio
profile and behaviour epoch change, without changing either chip.
Test the bit-3 toggle in isolation and while POKEY plays, including
same-timestamp edges and split/resume equality.

## 6. Firmware, media and controllers

Use the stock 2 KiB monitor through real SALLY reset/vector reads.
With missing or invalid stock firmware, give a typed firmware error
on the stock launch path. The board model and firmware revision are
independent selections. See [board] note 4 for both stock SHA-1s and
the reported revised-monitor compatibility limits. Keep the test-only
`firmware/a5200-testboot` and the later open BIOS (#469/#564) as
explicit firmware roles that both execute on SALLY. Neither replaces
the user's stock BIOS silently. Cartridge and logo reads go through
the active mapper. The 4-port variants share the same NTSC logical
profile in this milestone. The 2-port profile changes wiring and keeps
jacks 3–4 idle/disconnected. An open cartridge interlock stops the
machine and closing it starts a cold boot (U-1946).

Resolve once for scan, open and headless using [cartridge] notes 4–7.
Use size-valid explicit override, exact normalized-payload SHA-1 with
a concrete scheme, validated CART header, heuristic, then typed
ambiguity with candidate IDs. Reject an invalid override. A malformed
header never proves a scheme. The resolver returns provenance and
diagnoses disagreements.
Tier 1 is 4/8/32 KiB linear and the separate one-/two-chip 16 KiB
maps (#507). Tier 2 adds Bounty Bob types 7/159 and SuperCarts (#522).
Follow the documented mirror, pre-switch Bounty Bob read and
post-switch SuperCart read edges on real bus accesses. Other frontends
must never reinterpret an accepted payload using their own heuristic.
The libretro path reports the unsupported family per [M-A52 #438].
It cannot silently open it on another core.

Record accepted timestamped inputs in guest terms: absolute unsigned
8-bit position per axis, keypad levels, lower and upper fire, with
relative motion for the later CX53 profile. The stock CX52 maps 0–255
to the nominal 1–227 pot range (round nearest, with 128 mapped to
114). Port inputs and power changes integrate existing charge before
changing slope. Use CONSOL[1:0] for the 4-port multiplexer or bit 0 for
the 2-port multiplexer. Only the selected keypad and upper fire feed
the POKEY scan. Supply KR1 from the duplicate codes and KR2 from upper
fire at modifier/BREAK taps. Lower fire is the active-low GTIA trigger
for its own jack. CONSOL[2] powers CX52 pots and gates CX53 calibration
as in [board] notes 8–9. Disconnected pots use zero rate and POKEY's
228 slow / 229 fast timeout. GTIA's internal latch starts at `$F`,
so the four undriven CONSOL input bits read zero. The board starts
with jack 1 selected and pots off until GTIA reports a changed latch
(U-1927). The separate bit-3 mix starts at zero and follows CONSOL writes
as in §5. Reset on the keypad
is a key input. The apparent repeat of a held keypad key with
debounce off comes from duplicate matrix codes reaching the scanner
32 taps apart. POKEY adds no independent typematic timer. Host mappings
(analog, mouse or digital with synthesized centre) stay outside machine
identity. Pin the guest device profile per jack and model for the session.

## 7. Power-on and state

Use machine tag `A520` and tie revision **1**. The initial board used
behaviour epoch and positional schema revision **1**. Controller support
(#502) advanced both to **2**. Native GTIA and board PCM output advance both
to **3** and add the `A5AV` continuation chunk. The fingerprint includes the
static composition and boot identity. Bind normalized media SHA-256,
resolved mapper and geometry, actual BIOS SHA-256 and role, board model,
guest device profiles, NTSC timing, power-on profile and seed, plus
canonical audio profile. File, movie verification and peer handshakes
validate that identity. Movies and peers also bind claim-relevant
resolver provenance, frame convention, accepted input format and initial
state digest. A filename or unverified catalogue entry cannot substitute
for a loaded image's identity.

Default to `Seeded` with `0x546F7765724F6650` and the indexed fill
from [ADR-0003] §9. Use it for undefined DRAM, initial retained bus and
unspecified power-on scalars with stable fill IDs. Keep every reset
value the chip specs define, including ANTIC's initial beam and disabled
DMA/NMI, GTIA's latches, POKEY's cold profile with IRQEN zero and
SALLY's reset sequence. The BIOS subsequently performs its normal
initialization by bus writes. Seed or profile changes require a cold
boot. A board warm reset holds SALLY in reset and applies ANTIC's warm
reset rules. GTIA and POKEY have no reset input. Their state remains
available to the firmware, including the POKEY INIT sequence through
SKCTL. No host entropy or clocks enter the machine. U-1951 tracks the
physical distribution.

| Form | Contract |
| --- | --- |
| Slot | Same-instance stamped memory and exact scalar continuation at any exclusive cut. |
| Positional | Fixed geometry and schema for the resolved machine, including pending work at a mid-slot cut. |
| File | Versioned chunks, stable instance paths and block keys, validated identity and checksums. Immutable media is supplied by hash. Support ordinary user saves at field cuts, while the component codec retains mid-cut continuation for deterministic replay. |

Save board time and input queue/cursor, bus and pending transfer
including held read, CPU pipeline and pin samples, mapper banks,
ANTIC buffers/slots or enough canonical phase to rebuild their
suffix, GTIA shifts/collisions/delayed writes and partial colour
context, controller/POKEY scan and charge phase, IRQ/NMI, audio and
mixer state. Capture phase and output cursors needed for a split.
Keep accumulated output and observer journals in the session with
marks to resume or truncate/rebuild them under [ADR-0013]. Derived
tables and work buffers can be discarded if rebuilding them preserves
the next edge and visible ordering. No reread of side-effectful
addresses to reconstruct a pending byte.

Stage and validate identity, geometry, domain/cut, schema, chunks,
checksums, deadlines and continuation invariants before swapping live
state. Wrong identity or malformed state leaves machine, output and
observer journals untouched. #476 registers the tag and baseline
identity. Each owning cut appends its layouts to `schemas/a5200.lock`
or `schemas/shared.lock` for shared chips, refreshes the applicable
[standalone IDs] and versions changes. Bump behaviour epoch for
observable semantic changes. Test uninterrupted, split, restored and
debugger-stopped/resumed runs against the same ordered bus, pins,
video/audio, machine digest and observer journals.

## 8. Integrity and acceptance

Apply one dispatch-time session gate under [ADR-0005] §10.

| Condition | Hardcore | Ranked | Verify |
| --- | --- | --- | --- |
| Stock BIOS identified by allowed hash | Eligible | Eligible | Eligible if pinned by movie |
| Testboot, open or other BIOS | Refuse | Refuse | Refuse |
| Concrete scheme by normalized payload hash | Eligible | Eligible | Eligible if pinned |
| Header-only scheme, heuristic or explicit override | Refuse this resolution provenance | Refuse this resolution provenance | Admit recorded concrete scheme, provenance and payload identity if replay resolves identically |
| Default or host-generated recorded seed | Eligible | Eligible | Replay recorded seed |
| User-chosen seed | Refuse | Refuse | Admit if recorded |
| Guest device profile or board model | Fixed at cold entry | Fixed at cold entry and matched to peer protocol | Fixed to movie identity |
| Palette, artifact filter, crop and host mapping | Allowed | Allowed | Allowed, sealed guest events govern replay |
| Cheats, debug mutation, external state load/rewind | Refuse | Refuse | Refuse |
| Interactive debugger | Explicitly leave before attaching | Explicitly leave before attaching | Explicitly leave before attaching. Sealed Verify may use trace-only Inspect |
| Source and pace | Local input, pace bound | Local and confirmed peer input, pace bound | Sealed movie events, no pace bound |

Refuse a disallowed dispatch without changing state or silently dropping
a claim. Explicit exit ends the claim before granting debugger access.
A warm reset or state load does not restore eligibility. Re-entry
requires a clean cold power-on with the appropriate identity and input
source. Only driver-private same-epoch recovery allowed by ADR-0005
can restore under a claim. Publish confirmed output and effects.

Use the steady-state table and the per-slot reference path under the
same clock/stop contract. Batch only across intervals with no earlier
bus, pin, output, input or stop deadline, and compare the paths with
live DMACTL/HSCROL and saturated DMA. Bound per-line storage and
reuse field and audio arenas. #511 establishes a single-thread
unthrottled baseline for blank, active DMA and mid-line changes,
including PCM and canonical video and reporting fields/s versus the
native rate. Continuous real-time with native capture is the minimum
for the desktop path. Measure with Play, Inspect without collectors and
Inspect with collectors before tuning. Speed never changes tie policy.

Play compiles out observation. Route every debug collector in
#534–#561 through one non-generic session `A5200SharedObserver`
and a single Inspect scheduler instantiation. Use exclusive stop and
receipt semantics in [ADR-0013]. Observer enablement preserves the
machine and native output digests and keeps prior families' scheduler
symbol budget.

| Cut | Required evidence |
| --- | --- |
| #476, #479, #483 | Register identity and timing. SALLY hold and interrupt witnesses, real reset/vector trace, bus ownership, atomic wrong-identity rejection and restore at every CPU phase. |
| #488, #491 | Steady/abnormal DMA, suffix invalidation, line-248 prediction with VBI disabled, NMI and WSYNC ties, GTIA packing and split mode-9 artifacts. |
| #496, #502 | Shared POKEY pins and native edges, IRQ/pot/mux tie matrices, 2/4-port fixtures and separated chip/board audio witnesses. |
| #507, #522, #529 | Resolver/mapper agreement across entry points, real hotspot order, typed ambiguity and controller profiles. |
| #511, #517, #534–#561 | Native session, claim gates, presentation isolation, stop/resume and zero-cost observer checks. |
| #564 | Open BIOS executes through the same board and firmware gate. |

Hardware evidence and unsettled choices remain in the [unknowns index]
under U-1900–U-1903 (SALLY), U-1905–U-1917 (ANTIC), U-1925–U-1932
(GTIA), U-1935–U-1944 (POKEY) and U-1945–U-1954 (board, controls and
cartridges). The ADR's logical phases, codec and identity rules are
TopEmu contracts.

[M-A52 #438]: https://github.com/Tower-of-Power/topemu/issues/438
[architecture #473]: https://github.com/Tower-of-Power/topemu/issues/473
[M-A78 #673]: https://github.com/Tower-of-Power/topemu/issues/673
[SALLY]: ../../crates/top-6502/src/lib.rs
[ANTIC]: ../../crates/top-antic/src/lib.rs
[GTIA]: ../../crates/top-gtia/src/lib.rs
[POKEY]: ../../crates/top-pokey/src/lib.rs
[board]: ../../crates/top-core/src/a5200/mod.rs
[cartridge]: ../../crates/top-cart/src/a5200/mod.rs
[oracles]: ../../corpus/oracles/A5200.md
[clean-room policy]: ../process/CLEAN-ROOM.md
[unknowns index]: ../unknowns/INDEX.md
[U-1910]: ../unknowns/U-1910-antic-wsync-held-bus.md
[standalone IDs]: ../../crates/top-core/tests/standalone_ids.rs
[SMS precedent]: ../../crates/top-session/src/sms.rs
[Atari 2600]: 0020-atari-2600-family.md
[Neo Geo Pocket]: 0019-neo-geo-pocket-family.md
[ADR-0003]: 0003-state-model.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[ADR-0030]: 0030-pixelcode-and-source-id.md
[ADR-0031]: 0031-wide-timebase-and-video-spans.md
