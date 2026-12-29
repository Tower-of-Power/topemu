<!-- SPDX-License-Identifier: MPL-2.0 -->
# Midway Zeus implementation plan

**Proposal · 2026-12-29 · [Hardware study](README.md) ·
[U-6340..U-6389](../../unknowns/RANGES.md)**

Deliver **Zeus 1 and Mortal Kombat 4 first**. Prove the same design
with Invasion's optical inputs. Open the Zeus II milestone with banked
ROM and a new command processor, then qualify The Grid and Cruis'n
Exotica separately. Each reaches a single-cabinet gate before linked
play. This study registers no games, reserves no numeric device IDs
and makes no compatibility or performance claim.

## 1. Decisions and integration points

[ADR-0075](../../adr/0075-arcade-family.md) owns Arcade registration,
media and identity. The audit refers to [TopEmu 2e19e69](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d).
The two proposed driver keys `zeus` and `zeus2` get separate board IDs
and behaviour epochs within `Family::Arcade`. One implementation crate
can share DSP buses and cabinet wiring while keeping incompatible register
files, CRTs and state layouts separate. Clones remain games on a board.

| Owner | Work and boundary |
|---|---|
| `top-arcade` family | Append stable IDs at implementation in [driver.rs:9–42](../../../crates/top-arcade/src/driver.rs#L9-L42). Add reviewed set declarations alongside [romset.rs:7–26](../../../crates/top-arcade/src/romset.rs#L7-L26). Reuse assembly, DIP, video and retained-media declarations. |
| `top-machine-arcade` machine | Add a cabinet adapter in `src/drivers/zeus.rs`, entries and closed dispatch in [drivers/mod.rs:49–159](../../../crates/top-machine-arcade/src/drivers/mod.rs#L49-L159), and identity/codec adapters beside [state.rs:23–80](../../../crates/top-machine-arcade/src/state.rs#L23-L80). Join typed regions, deadline, events and output sinks here. |
| `top-arcade-zeus` new family | Own board configuration, clock phases, C32 bus targets, control ASICs, PIC wiring, wave and frame stores, separate graphics front ends, scanout, cabinet pins, link sockets and DCS routing. Share only behaviour with matching tests. |
| `top-tms320c3x` new chip | C32 first. Register file, integer-backed TI arithmetic, decoder, pipeline, cache, internal RAM, external strobes, DMA, timers, serial, interrupts, reset and boot modes. |
| `top-adsp21xx`, `top-dcs` new shared chips | Coordinate interfaces and fixtures with Killer Instinct 1/2 as in §2. Keep the two chips independent. |
| PIC and link devices | Start with pin-level boundaries. Check for an existing compatible core when implementation begins. If absent, specify PIC16C57 execution in a reusable chip before firmware qualification. Split controller and PHY when a second consumer or independent conformance suite warrants it. |
| Host | Use the Arcade runtime, `top-systems` facade and `Launch::Family`. Family debugger methods belong in `top-host-api/src/debug/family/arcade.rs`. Add localized cabinet text only to `locales/<lang>/arcade.ftl`. |

Follow [CONTRIBUTING](../../../CONTRIBUTING.md). Declare layers and
permitted dependencies in crate metadata with lock entries on introduction.
The machine depends on both families. Neither imports the other. The
board composes concrete chip instances and may use `top-audio`. No
chip-to-chip dependency, family-to-kernel edge, per-access dynamic dispatch
or host renderer inside a chip. Review an ADR before changing shared
contracts, especially variable scanout timing or shared audio interfaces.

**Evidence discipline.** Start each implementation with the corresponding
`//!` contract from [the study](README.md). Include part, overview, map,
numbered quirks, remaining unknowns, manual pages and pinned file:line
citations. Implement from that contract and independent tests under
[CLEAN-ROOM](../../process/CLEAN-ROOM.md). Mark comparison-only tests
`single-source`. Implement supported behaviour while research continues.
Report unsupported operations with the first unresolved observable effect.
A substitute for missing behaviour requires a [hack record](../../process/HACKS.md).
No such substitute is proposed here.

## 2. Shared silicon handoff

### C32

[Study §2](README.md#2-c32-and-board-buses). The chip accepts reset and mode
pins, INT and TCLK transitions and external transfer completions. A request
identifies strobe, word address, access type, width, lane mask, requester
and phase. A stalled request survives any cut. Commit a side effect only
once when accepted. Expose side-effect-free inspection of pending fetch,
issue and writeback, both DMA phases and the next internal deadline.

1. Write a decode coverage matrix against TI Appendix A and §13.6,
   including conditional, parallel, reserved and revision-dependent forms.
   Generate legal operand permutations and malformed neighbours from our
   tests. Check reads, AR collisions, flags, writes and cycle counts.
   Never assume undefined opcodes trap [T p. 13-9].
2. Use a raw extended register type. The existing
   [top-softfloat/src/lib.rs:1–40](../../../crates/top-softfloat/src/lib.rs#L1-L40)
   specifies IEEE arithmetic. Keep TI unpack, alignment, narrowing,
   normalization and flag logic in the C3x chip. Test both 16-bit formats
   exhaustively, powers of two on either side of zero, cancellation,
   saturation, half ties of each sign and altered low guard bytes in MPYF.
   Compare with an independent integer/rational test oracle at each
   architectural rounding point. Reuse IEEE operations only for ports
   independently established as IEEE.
3. Build fetch and delayed transfer timing before running lists. Verify
   relative bases with P=100 and displacement 5 (106 standard, 108
   delayed), pending IRQ at each slot, false conditions, count 0/1,
   interrupted blocks, RPTS with code modified by DMA and an uncached
   fetch after invalidation. Test a stalled second bus beat after restore.
4. Qualify timer hold/restart, writes at compare, 32-bit wrap and zero
   period. Force both channels against the CPU on shared and disjoint
   ports, pause between read and write, deliver independent sync events
   and check terminal IRQ after the final wait. Publish assumptions and
   variant results for U-6340..U-6344.

### One DCS interface for two boards

[Study §6](README.md#6-dcs-and-dcs2). Agree a single shared-chip change
sequence with the Killer Instinct plan. Land the common API and synthetic
fixtures once. If KI lands first, extend its devices. If Zeus starts first,
preserve KI's 2K map and auto-ack witness from day one. Do not fork either
core. A Seattle ADSP-2115 fixture follows separately from the Zeus gate.

- **DSP owner.** Begin with ADSP-2105 and add ADSP-2104. Derive the
  instruction-level spec from Analog Devices manuals before completing
  the core. Own internal PM/DM, boot assembly, arithmetic, shifter,
  MAC rounding, register banks, both address generators, loop and status
  stacks, interrupts, timer and SPORT deadlines. Expose resumable external
  PM, DM and boot-byte cycles, serial pins and IRQ inputs. Test paired
  old-source reads, negative modifiers, bit-reverse, circular wrap,
  timer wake and interrupt return.
- **DCS owner.** Provide external PM/DM, shared SRAM once with the
  appropriate views, ROM paging and boot data, optional SDRC, reset,
  independent command/reply latches, status and IRQ2 output. A clocked
  receiver accepts serial data and frame edges and emits native sample
  lanes. Select population by chip configuration. The DCS chip does
  not import the processor or know a host address.
- **Board owner.** Connect the two contracts. KI stages data and clocks
  a command on a host edge. Zeus maps I/O ASIC writes, explicit ACK,
  possible FIFO pins and the speaker harness. Preserve channel order
  through the native sink, then apply verified cabinet routing. A command
  write alone never produces PCM.
- **Joint gate.** Deliver an authored PM boot program in each layout.
  Trace command, DSP read, delayed ACK, reply, host read and ACK. Verify
  KI read release versus Zeus explicit release on the same event sequence.
  Exercise KI 10 MHz mono with divider 9 and Zeus 16 MHz stereo with
  divider 7, both nominal 31,250 frames/s. Distinct signed impulses,
  ring wrap, reset mid-word and SDRC remap must survive arbitrary cuts.
  Check that an SDRC change leaves a simultaneous 2K instance untouched.
  Share tags only for equivalent state contracts.

## 3. Media and cabinet admission

**Inventory facts** [B 1540–1672,1676–1810,1935–1957,2016–2034 in
the study's source key](README.md#references), `single-source`.
Sizes here are bytes. Pair x16 sockets into successive little-endian
32-bit words. Destination lanes start at offsets 0 and 2, stride four.
Record actual population independently of logical aperture.

| First fixtures | CPU and data | DCS |
|---|---|---|
| MK4 3.0 and 2.1 | Four pairs of 2 MiB members, U10–U17, 16 MiB populated in 24 MiB. Version 1.0 lacks U16/U17 | 16 MiB aperture erased FF, low byte of each word. U2 1 MiB, U3–U5 2 MiB each, starts 4 MiB apart |
| Invasion 5.0 | Five such pairs through U19, 20 MiB in 24 MiB | Same stride, four 2 MiB members |
| Exotica 2.4 | Two pairs of 2 MiB members fixed, five pairs of 4 MiB members banked in 48 MiB. Banked pair order U14/15, U16/17, U22/23, U24/25, U18/19. Split variant divides the last pair across U18–21 | 12 MiB contiguous, mirror the first 2 MiB member once then append two 4 MiB members |
| Grid 1.2 | Two pairs of 1 MiB members in 8 MiB fixed, three pairs of 4 MiB members at the start of 48 MiB banked | Three contiguous 4 MiB members |

Use [the existing region resolver](../../../crates/top-arcade/src/romset.rs#L300-L497).
Declare fixed, banked, audio and PIC roles with exact member lengths,
CRC32 and SHA-1, source revision and reviewed lane operations. Audit
the PIC independently, including the Grid member shorter than its region.
A container hash never establishes electrical correctness. Test merged,
split and self-contained clone layouts in ZIP, 7z and directories, renamed
members, missing devices, bad hashes and overlong loads. Use complete
recipes when a clone omits a parent's pair so inheritance cannot silently
populate absent sockets. Exercise split and full layouts with generated
patterns. Prove byte identity where the resulting regions match and bind
different wiring separately.

No disk dependency for these sets [study §7](README.md#7-cabinet-security-and-retained-state).
If U-6375 establishes a fitted drive, scope a separate population with
ATA command and IRQ timing, read-only verified CHD base and per-game
writable overlay under ADR-0075 §3 and [ADR-0070](../../adr/0070-save-media.md).
Keep firmware, media, keys, memory captures and extracted assets outside
commits, PRs and issues. Only hashes identify private inputs.

[Cabinet inputs](../../../crates/top-arcade/src/cabinet.rs#L6-L49)
are active high. Map logical buttons 1–6 to high kick, high punch,
block, low kick, low punch and run as a proposed default. Apply polarity
once at the pins. Keep slam, test and service distinct. Extend timestamped
cabinet events for door, volume, gun, wheel, pedals, keypad and relative
movement as needed under [ADR-0065](../../adr/0065-controls-pointers-and-vibration.md).
Follow the separation in [model1.rs:230–265](../../../crates/top-machine-arcade/src/drivers/model1.rs#L230-L265).
A digital update must leave analog samples intact. Keep feedback and
lamps observable with physical output disabled during qualification.

## 4. Scheduling and state

**Proposed.** Use `DomainId::Arcade` with a 60 MHz input grid for
published cuts. Keep independent rational phases for H1, timer inputs,
the nominal 66,666,700 Hz graphics reference, programmable dots, ADSP,
PIC, serial clock, RTC and link. Compare fractional timestamps with
checked wide integer arithmetic before rounding to a published cut.
A faster domain may cross multiple edges per tick. Carry residual phase
through divider writes according to chip rules. A common time tag gives
no ordering across cabinets.

At equal timestamps sample pins and requests from the preceding state,
arbitrate shared resources, commit accepted beats, then propagate new
lines to the next eligible sampling edge. Apply device exceptions such
as TI timer writes winning over counter updates. This is a proposed
ordering to test at each interface. Save pending edges, stalls and
arbiter history. Never use wall time, host scheduling or GPU completion
as a guest clock.

**Integration hazard.** [driver.rs:44–79](../../../crates/top-arcade/src/driver.rs#L44-L79)
computes boundaries from a launch-time ratio. Zeus can reprogram totals.
Use that metadata only for the nominal initial mode. Route actual field
completion, pacing, restore validation and capture through board CRT
deadlines. Audit fixed-rate callers before admitting the first changing
mode. Test an early and a late mode change with no dropped or repeated
frame, and independently sample blanking, sync, display-base and FIFO
interrupt edges. Presentation disabled still advances rendering, DMA,
scanout and serial output.

**State contract** [ADR-0075 §2](../../adr/0075-arcade-family.md).
Preserve `ARCD` and `ARC0` at [0,0,0,0] for the common board selection,
tick and DIP bank. Allocate unique four-byte driver tags after checking
existing schemas. Use these proposed paths for active instances.

| First path byte, remaining bytes zero | Continuation |
|---|---|
| 1 | Board epoch, phases, extra DIP bank, RAM and ROM selector, I/O, watchdog, cabinet and retained-device state |
| 2 | C32 including cache, held repeat word, delayed transfer and DMA temporary data |
| 3 | Active graphics generation, partial FIFO/list, wave lanes, upload and primitive state, pending pixel writes, display and beam |
| 4, 5 | ADSP then DCS, external aliases stored once, both latches, partial serial word and resampler phase |
| 6 | PIC instruction, ports, ready phase and retained bytes |
| 7 and above | Fitted auxiliary devices, PHY, link queues and peer-visible times only when present |

Append layouts to `schemas/arcade.lock` and shared chip layouts to
`schemas/shared.lock`. Extend `crates/top-systems/tests/standalone_ids/arcade.rs`.
Bump chunk versions on layout changes and the affected board epoch on
behaviour changes. Bind board, clock, resource table, assembled digest,
firmware, cabinet wiring, DIPs, deterministic RTC initialization and
effective execution profile. Persist CMOS or timekeeper, ZPRAM and PIC
store independently using [nvram.rs:3–18](../../../crates/top-arcade/src/nvram.rs#L3-L18).
Mutable battery bytes belong to state. Restore validates all lengths,
cursors, pending operations, phase ranges and identity before replacing
the current machine. Never serialize host pointers or derived GPU caches.

## 5. Milestones and exit tests

These are proposed gates. A passing comparison fixture records agreement
at its stated confidence. It cannot settle an open hardware question.
Keep the first failing observable event for every blocked gate.

### M0 — Media-free contracts

1. Land the §2 C32 instruction and bus tests and the joint KI/Zeus sound
   fixtures. Exercise each on its own before connecting a cabinet.
2. Build synthetic fixed and banked regions with a different tag in each
   byte lane and at every aperture edge. Test assembly, cold reset, a
   pending access across save/load and rejection of the wrong board.
3. Expose read-only inspection of transactions, FIFO occupancy, list PC,
   render and display bases, beam position, IRQ causes, DCS flags and
   switch state. Reading a probe must never pop, acknowledge, advance a
   pointer or clear an interrupt. Compare runs with probes on and off.

### M1 — Zeus 1, Mortal Kombat 4

1. **Reach RAM from reset.** Establish straps and vector units with
   U-6340. Verify the first ROM fetch, RAM writes and first RAM execution.
   Run an authored diagnostic that transfers tagged words by both DMA
   channels during a timer interrupt. Reconcile CPU stalls, data order,
   cache contents and terminal IRQ with bus tests. A manually populated
   test RAM is useful for device tests only.
2. **Bring up the cabinet.** Connect the PIC ports and firmware, I/O
   enable phase, both DIP banks, CMOS, RTC, watchdog and the DCS2 ROM
   population. Check a denied write, a successful armed write, a denied
   second write, restart and power cycle. Verify a command and a reply
   overlapping a switch read. Test the native two-lane waveform before
   speaker routing. Require verified firmware for the firmware gate.
3. **Prove the stores.** Write four distinct halfwords C0, C1, Z0, Z1
   into a pair through B0/B2. Test each lane mask, trigger choice, B4
   readback and row carry. Reverse high/low staging and repeat in wide
   mode. Fill the second page with a different pattern. Change CC during
   a line, check the last old and first new sample and read both pages
   back. Establish the sampling edge before claiming split-line accuracy.
4. **Consume work over time.** Bound FIFO capacity and measure producer
   stalls and INT2 independently of raster completion. Stop after every
   word of a transform and chained list. Follow each packet with a
   distinguishable register write. Compare its commit time and address.
   Test zero length fields, end markers, replacement pointers and
   exhausted budgets. A stalled producer must never duplicate a command.
5. **Draw in software.** Step the scalar pipeline through clipping, setup,
   span edges, texture fetch, shading, depth and destination writes.
   Preserve in-flight work across a mid-quad cut. Use two adjacent quads
   with a shared edge, one vertex behind the near plane, both windings,
   equal and adjacent Z, write inhibit, a keyed texel at a tile boundary,
   a palette change and saturating additive overlap. Compare all colour
   and depth lanes including untouched locations. Vary normals and
   distance independently to isolate lighting and fog.
6. **Qualify MK4 3.0.** From cold boot record the first failing System
   Test item or reach the menu. Check PIC, CMOS, clock, fast RAM, both
   wave banks, display interrupt, graphics, sound and the two six-button
   panels separately. Require attract, coin, starts, a two-player match,
   resume during the match and persistent settings after power cycle.
   Compare the same sequence on 2.1 and 1.0, especially packet alignment
   after opcode 25. Require an observed mode transition for any change of
   framing. Do not select packet length by ROM revision.

### M1b — Invasion on the same board

Reuse the Zeus 1 graphics and audio devices unchanged. Add optical
window, trigger and detector lines against scanout. Exercise two guns
on one line, a dark field, mirrored monitor, edge and offscreen shots,
reload and independent interrupt clear. Pass calibration and a two-player
sequence across restore. A host pointer hit test cannot qualify the
beam detector.

### M2 — Zeus II, one cabinet at a time

1. Switch to the longer RAM aperture and fixed/banked ROM bus. Sweep
   selectors 0–3, compare populated and empty sockets and change banks
   between fetches. Verify ZPRAM alias and enable, timekeeper latch and
   rollover, PIC clock relation and a disconnected 1394 port.
2. Test the independent 32-bit register map, both address carries,
   palette and control-store loads, fill groups, pair enables and both
   colour/depth packings. Read through the frame port after each draw.
   Requalify programmed totals, mode changes, INT0 and INT2 on this ASIC.
3. Decode uploaded work from content and state. Relocate a program, then
   alter its contents at a fixed address. Check the first differing
   consumed word, retained vertices and emitted primitives. Sweep signed
   coordinates, TI and projection port formats, perspective, depth floor,
   alpha and destination readback. U-6371 blocks qualification of any
   program whose effects are still inferred solely from its address.
4. **The Grid 1.2.** Exercise retained mesh vertices and interpolation,
   then simultaneous 49-way movement, trackball wrap and keypad input.
   Pass controls, sound, attract and a single-cabinet game with a restore
   between relative motion and a counter read.
5. **Cruis'n Exotica 2.4.** Check full and split socket assemblies. Run
   calibration and service output tests with wheel force captured at
   the device pins. Sweep ADC inputs across conversion boundaries while
   scanning keypad and gear lines. Finish a race alone and replay the
   same input stream from a checkpoint during a turn.

### M3 — Connected cabinets and optional hardware

Model local controller, PHY, cable topology, arbitration, bus resets,
cycle timer, packet arrival, receive queues, causes, masks and INT3.
Exchange timestamped events only up to the next peer-visible deadline.
Start with two local instances. Compare one combined run to interleaved
runs of unequal lengths. Snapshot the group at a common cut including
in-flight packets. Verify link diagnostics, distinct and duplicate IDs,
master loss, unplug, reconnect and the Exotica enable/power-cycle sequence.
Scale to four driving cabinets and six Grid cabinets. Require agreed
peer state after a race or match and group replay. Keep the optional
storage investigation independent of link qualification and introduce
ATA only on evidence from U-6375.

## 6. Reproduction and performance

**For every gate**, run a continuous baseline and a fixed sequence of
unequal cuts, including one tick before, on and after the observable
edges. Save, destroy, restore and continue at each interesting cut. Replay
timestamped inputs from cold start and mid-run. Compare canonical state
bytes, bus events, deadlines, IRQ edges, raw stores, scanout samples,
native PCM, persistent writes and peer traffic. Report the first
divergent tick, actor, address, mask and effect. Include presentation-off
runs and different host architectures. Keep synthetic tests unconditional.
Skip private-media tests with an explicit reason when inputs are absent.
Record revision, hashes, cabinet setup, input schedule and evidence level
without distributing media or dumps.

Start with **Exact only**. The interpreter, per-transfer buses, clocked
serial path and scalar integer software rasterizer remain the reference
under [VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md)
and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md).
Profile host cost per emulated second by device and by scene after the
gates above. Preserve guest clocks, processor time and visibility at
every speed. A host performance shortfall cannot relax a hardware deadline.

| Later candidate | Required guard and fallback |
|---|---|
| C32 decoded blocks | Match fetch mapping, instruction cache and code generations. Stop before interrupts, repeat or delay boundaries, stalls and possible DMA interference. Invalidate on visible writes, bank and cache changes. Resume at the next undecoded instruction. |
| Wave bursts and integer SIMD | Batch only independent lanes up to the next conflict, observer or scheduler cut. Check wrap, partial enables, overflow and rounding. Step the first unsafe beat or pixel in the scalar model. |
| GPU integer compute | Use a host adapter with deterministic tile ownership, exact integer widths and primitive order per destination. Prove inputs stable and destinations disjoint across workers. Reject overlapping source/destination regions, unproved read dependencies and unsupported arithmetic before submission. |

For a GPU trial, bound batches at CPU readback, depth dependencies,
palette or program changes, page alias, blanking, beam visibility,
mode changes, interrupts and state cuts. Keep tentative output separate.
Publish only the results due at each guest edge. Wait on the host if
necessary. On failure discard uncommitted output and recompute from
the last committed state. Host completion order, floating interpolation,
fixed-function depth/blending and presentation filtering cannot define
a guest pixel. Rebuild derived caches after restore.

Name the replaced model, guard, class and fallback in each module header.
Give every path an off switch. Test both sides of each guard, all enabled
combinations and fallback before a side effect. For **Proved**, require
byte equality and interchange states and movies in both directions with
the path off and on. **Play** may also admit **Accepted** paths by recorded
decision naming the reference emulator and observation granularity.
Each still owes a proof. A demonstrated difference requires removal from
Play until fixed. Only **Fast** may expose **Approximate** behaviour with
the difference stated in help and source. Bind effective profile, schedule
version, parameters and all consulted Accepted or Approximate data digests
to identity. A profile change requires cold boot and separate slots.
Proved switches leave identity unchanged. No title, code address or
profile supplies an answer. Native firmware services would need the same
model, guard and tests as any other fast path.
