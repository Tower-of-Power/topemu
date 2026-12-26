<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Model 1 implementation plan

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `model1`
- Board: `crates/top-arcade-model1`
- Input: [hardware research](README.md), especially §§2–9 for the board contract
- Unknown range: U-5760..U-5799 in [RANGES.md](../../unknowns/RANGES.md)
- Status: proposal. [ADR-0075](../../adr/0075-arcade-family.md) is accepted.
  Coordinate the shared V60 and MultiPCM work with System 32 before implementation.

## 1. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | Register one Arcade board and one game per set. | The archive parent determines lookup. A cabinet profile determines wiring and resources. |
| D2 | Share `top-v60` and `top-multipcm` with System 32. Write one `top-mb86233` core for five instances. | Clock, bus selection and program identity belong to the board. |
| D3 | Make five-chip MB86233 LLE and a deterministic software rasterizer the exact model in M1. | The game program controls FIFO traffic. Geometry programs produce the input to the sorter and raster stages. |
| D4 | Use an 80 MHz rational board grid and save every independent phase. | Main, DSP, pixel, FM, PCM and serial inputs have integer divisors. The second I/O board needs a remainder. |
| D5 | Keep link peers and physical feedback out of the first single-cabinet gate. | Local communication registers and diagnostic outputs remain testable without a network or motors. |
| D6 | Admit fast paths only after the exact model works. | A missing profile must affect speed alone. |

D1 follows ADR-0075. D3 and D6 follow the [model-first principle](../../VISION.md)
and [fast-path policy](../../process/FAST-PATHS.md). D2, D4 and D5 specify
the proposed integration. Hardware evidence is in [§§1–9](README.md).
Follow [CONTRIBUTING.md](../../../CONTRIBUTING.md) and
[CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). Before each implementation,
write the contract, numbered quirks, unknowns and pinned source lines in
the device module header. Tag tests based on one model `single-source`.
No shortcut substitutes for missing hardware knowledge. Any workaround
needs a [hack entry](../../process/HACKS.md).

## 2. Crate map

| Location | Layer | Responsibility |
|---|---|---|
| `crates/top-v60` | chip, shared prerequisite | V60 decode, execution, exception state, restartable memory and I/O transactions |
| `crates/top-multipcm` | chip, shared prerequisite | One 28-voice YMW-258-F, sample reads and native stereo output |
| `crates/top-mb86233` | chip, Model 1 prerequisite | One DSP, instruction timing, arithmetic and four independent word spaces |
| `crates/top-softfloat` | library, existing | Integer-backed binary32 operations, explicit environment and flags |
| `crates/top-arcade-model1` | family, new | Typed board regions, clocks, buses, IRQs, TGP wiring, video ASICs, I/O, audio and mutable board state |
| `crates/top-arcade/src/driver.rs` | family | Append `BoardId::Model1` with the next free stable numeric ID and key `model1` |
| `crates/top-machine-arcade/src/drivers/model1.rs` | machine | Set recipes, typed region adapter, kernel deadlines, video/audio sink, persistent storage, state adapter |
| `crates/top-machine-arcade/src/drivers/mod.rs` | machine | Register games and auxiliary sets, add `ArcadeMachine::Model1` and closed dispatch |
| `crates/top-host-api/src/debug/family/arcade.rs` | host | Board-specific inspection, side-effect-free reads and trace controls |

Use `[package.metadata.top-arch]` on new crates and commit their lock entries
with implementation. The machine depends on both families. Neither family
imports the other. The board composes chip instances and may use `top-audio`.
No chip depends on another chip. Keep kernel execution in the machine and
host facilities above `top-systems::arcade`. Use the existing Arcade runtime
and `locales/<lang>/arcade.ftl` for family text. No new family declaration.

### 2.1. Shared chip handoff

Schedule one owner and one shared test corpus per chip. The Guardian can
start the first two in parallel with the dedicated DSP and board measurements.
Merge the interfaces and synthetic witnesses before either board relies on
them. Reconcile System 32 variants at that point. Do not fork either core.

1. **V60** ([§§2–3](README.md), [N 12–53, 86–104, 542–590]).
   Require a µPD70615 profile for Model 1. Keep µPD70616 mode differences
   explicit. Expose a resumable CPU with byte enables, instruction fetch,
   memory, I/O, wait/retry, interrupt acknowledge returning a source, reset,
   state and non-consuming inspection. Test both operand effective addresses,
   indexed and indirect forms, pre/post updates, ALU flags, strings, branches,
   stack frames, PSW and exception return. Split 32-bit and unaligned work
   into ordered external operations. Stall on the second half and prove no
   earlier side effect repeats. Keep 315-5465 and bank decoding on the board.
2. **MultiPCM** ([§9](README.md), [P 48–215], [Y 540–635]). Provide
   clocked port writes, a caller-supplied sample bus, native stereo frames,
   reset, snapshots and per-voice inspection. Parameterise the input clock.
   The board supplies two instances, two selectors and two independent ROM
   views. No Model 1 bank policy inside the shared chip. Agree register 07
   versus 0A and invalid-slot tests with System 32 (U-5792) before freezing
   the layout. The [System 32 handoff](../system32/plan.md#21-shared-chip-handoff)
   also specifies the per-voice state and independent bus tests.
3. **MB86233** ([§6](README.md), [B 76–107], [C 197–276, 726–1230]).
   Expose a resumable instruction, separate program/data/I/O/register-file
   accesses, GPIO, stalls, cycle debt and pending writebacks. Use
   [`top-softfloat`](../../../crates/top-softfloat/src/lib.rs#L11-L39)
   for IEEE operations. Implement model-specific rounding and exceptional
   results in the DSP. Neither game commands nor Model 1 lookup ports
   belong in this crate. Start the interface investigation in U-5774
   immediately. Map the four geometry processors before closing M1.

## 3. Milestone 1 — exact Model 1, Virtua Racing and Virtua Fighter

### 3.1. Catalogue and loader

**Documented**, single-source set assignments from [§5](README.md),
[D 1264–1439, 1811–1905, 2000–2002]. Target `vr` then `vf`.
Use the current [region operations](../../../crates/top-arcade/src/romset.rs#L11-L80)
and [dependency resolver](../../../crates/top-arcade/src/driver.rs#L46-L104).

1. Pin source revision and exact length, SHA-1 and CRC32 on every inventory
   entry. Review the load recipes separately. Use named CPU, graphics and
   default NVRAM roles plus stable separate roles for each DSP program,
   table, data ROM, PCM bank store, EEPROM seed and auxiliary processor.
   Assemble polygon lanes as groups of two bytes skipping two at offsets
   +0/+2. Check both ends of each lane, every bank boundary, erased gaps,
   word swap, reload cursor, and missing versus empty regions.
2. Resolve ZIP, 7z and loose directories, merged, split and non-merged sets,
   and device/BIOS search locations. Synthetic archives with different
   packaging must yield identical assembled digests. Reject unsupported
   profiles and missing, ambiguous or mismatched required members with
   typed errors. Preserve bad-dump flags on a successful match. Never
   infer the program from the title or accept a stale 5711 digest.
3. Exercise operator settings and save isolation. Model the 64 KiB battery
   and serial EEPROM as distinct declarations. Seed once when absent,
   persist through soft reset and never replace user contents on load.
   Test `vf` ranking initialization and `vr` calibration with fresh media.

### 3.2. Board, video and sound

1. **Bus and time.** Use `DomainId::Arcade` with five ticks per V60 clock
   and dot, two per DSP input, eight per sound CPU/PCM clock, ten per FM
   clock, twenty per first I/O CPU clock and 160 per serial clock. Schedule
   to the next visible event, without walking idle ticks. Expect 3,280 ticks
   per line, 1,390,720 per frame. Save a stable same-tick order for device
   completions, bus commits and IRQ sampling, and test competing edges
   against U-5761. A synthetic V60 reset stub switches banks, writes a RAM
   signature and services sources 0/1/3. Check mask readback, both clear
   commands, period zero, and vertical entry at line 384.
2. **Exact TGP milestone.** Run original synthetic DSP programs first.
   Check immediate and dual transfers, postincrement, branch/call/repeat,
   conflicting ALU destinations, old-product accumulation, halfway values
   and stalled reads. Pair with a V60 producer for 17 tagged requests,
   high-first and repeated half reads, full reply queue, four stride walks,
   wrap and save between halves. Then execute the supplied 5573 or 5724
   and **two 5571 plus two 5572 programs** on five independent states.
   Verify each program's fetches and transfer sequence, table accesses and
   handoff to the sorter. Missing routes or program evidence block this
   exit. A host display-list interpreter cannot stand in for the DSPs.
3. **Exact video.** Use project-authored list and model data from §§7–8
   as stimuli. Separately inject synthetic post-geometry faces to isolate
   the ASICs. Maintain ordered depth batches, clipped vertices, fixed-point
   edge accumulators, bounded spans and per-pixel pen/category data.
   Use explicit integer arithmetic or software float with defined rounding.
   Test every link and depth choice, ties across objects, zero-Z direct
   triangles, viewport flush, a wire crossing the screen, colour ramps,
   transparent holes, alternate pages and command 41 over a split HUD.
   Test identical RGB with different pens. Capture intermediate hashes
   before comparing the final 496 × 384 image. Never infer priority from a
   host renderer. Preserve upload and latch effects with presentation off.
4. **I/O.** Use [`top-z80`](../../../crates/top-z80/src/lib.rs#L2-L15)
   for the first I/O board. Test firmware-driven dual-port transfers, panel
   switching, EEPROM edges, ADC samples and output latches. Map logical
   active-high inputs to active-low pins once. The existing
   [cabinet input](../../../crates/top-arcade/src/cabinet.rs#L6-L49)
   is digital. Provide timestamped synthetic wheel and pedal values in M1
   through a board input adapter. Implement local comm register behaviour
   for standalone racing. Leave peer traffic and motor output disconnected.
5. **Audio.** Start [`top-m68000`](../../../crates/top-m68000/src/lib.rs#L783-L787)
   from synthetic big-endian vectors. Connect two
   [`top-i8251`](../../../crates/top-i8251/src/lib.rs#L11-L47) endpoints.
   Test 8N1 at ×16, 25,600 board ticks per character, ready versus empty,
   receive level 2, overrun and reset mid-byte. Validate derivative timing
   before relying on Intel defaults. Exercise both PCM chips with different
   generated ramps, 8/12-bit loops, active bank changes and key release.
   Advance [`top-opn2`](../../../crates/top-opn2/src/lib.rs#L498-L539)
   as YM3438, converting six FM clocks to one native slot. Test busy,
   both register banks and timer flags. Compare per-source samples then
   deterministic stereo output, carrying the resampler fraction.

### 3.3. Time, state and identity

Follow [ADR-0075 §2](../../adr/0075-arcade-family.md). Proposed four-byte
tags below require a collision check at implementation. Retain machine
`ARCD` and common `ARC0` at [0,0,0,0]. Append version 1 for the following
board layouts to `schemas/arcade.lock`. Paths show all four bytes.

| Path | Tag | Mutable contents |
|---|---|---|
| [1,0,0,0] | `AM1B` | Clock remainders, waits, IRQs, timers, bank, RAM, battery and inputs |
| [1,1,0,0] | `AM1T` | Shared RAM, addresses, half latches, queues, table inputs and geometry links |
| [1,2,0,0] | `AM1V` | Beam, pages, command progress, uploads, depth batches, coverage, frame stores, tiles and palette |
| [1,3,0,0] | `AM1A` | Sound RAM, serial lines, sample banks, mixer and resampler history |
| [1,4,0,0] | `AM1I` | Mailbox, I/O RAM, EEPROM pins and data, ADC conversion, switches and outputs |
| [1,5,0,0] | `AM1L` | Comm RAM, reset, flags, DMA, link state and pending events when fitted |

Use existing or newly appended `schemas/shared.lock` chip layouts at
[n,0,0,0] with n = 2 V60, 3 coprocessor, 4..7 geometry in socket order,
8 sound 68000, 9..10 PCM, 11 FM, 12..13 serial, 14 I/O CPU. Reserve
15 onward for optional processors and controllers. Include only active
instances. Save in-flight transactions and DSP register, pipeline and
repeat state. Rebuild derived caches. Bind board ID, epoch, grid, DIP
selection, profile, resources, seed identities and assembled content
digest. Mutable battery contents stay outside identity. Append changed
layouts with bumped versions, bump the board epoch for behaviour changes
and refresh `crates/top-systems/tests/standalone_ids/arcade.rs`.

### 3.4. Exit criteria

- Synthetic programs pass with exact execution and all shortcuts disabled.
  Restore at a blocked FIFO read, partially filled span, timer expiry and
  serial stop bit. Match subsequent state, bus, frame and audio hashes
  across different run slices and with observers on and off. Reject states
  with another board, program hash, cabinet wiring or chip identity.
- On owner media, both `vr` and `vf` boot through self-test to attract,
  show 2D and 3D together, produce FM and PCM events and audible output,
  accept credits and enter play. Capture racing gear changes and simultaneous
  attacks as separate checkpoints. Require five active DSPs with observable
  outputs and the software rasterizer. Report any unavailable media as
  skipped and the corresponding compatibility claim as unverified.
- Run an independent synthetic scene outside the catalogue. No input,
  timing, microcode result or draw rule may depend on a title check.

## 4. Milestone 2 — six titles, analog cabinets and LLE fidelity

1. Add `vformula`, `swa`, `swaj`, `wingwar`, `wingwaru`, `wingwarj`,
   `wingwar360` and `netmerc` from §5. Test parent replacement as a whole
   load chain. The [current resolver](../../../crates/top-arcade/src/romset.rs#L287-L345)
   retains unmatched inherited loads. Provide an explicit exclusion for
   the racing EEPROM when resolving Formula, and test that the link
   program changes. Verify the smaller Japanese digital sound region.
2. Extend the shared Arcade input contract with versioned analog channels
   and sufficient digital actions. Carry recorded samples through runtime,
   movies, state and debugger. Test centre, polarity, saturation, pedal
   calibration, both yokes, throttle and ADC multiplexing. Add the second
   I/O board's CTC/SIO/parallel logic and watchdog. Validate R360 operator
   exchanges without driving hardware.
3. Give Star Wars a further Z80 and serial port. Feed synthetic Layer II
   fixtures through [`top-mpeg1-audio`](../../../crates/top-mpeg1-audio/src/lib.rs#L2-L23)
   and check loop handoff, volume and stereo. For NetMerc compose
   [`top-i386`](../../../crates/top-i386/src/lib.rs#L2-L23) with the
   tracker bus and verify changing poses. Add versioned states for each
   fitted peripheral and reject mismatched resource tables.
4. Compare all three game programs, both geometry pairs and distinct
   data populations against measured checkpoints. Resolve outstanding
   arithmetic, stride, table, lighting and priority divergences or keep
   the affected fidelity claim open. Record first divergent tick, set and
   region hashes, PCB revision, DIP and seed hashes, inputs and confidence.
5. **Exit.** All ten recipes pass synthetic assembly and restore tests.
   Require single-cabinet boot, controls, representative gameplay, HUD,
   polygons, sound and replay for each of the six titles with exact LLE.
   Track each clone separately. A fixed pose, a missing sound board or a
   bypassed safety sequence cannot satisfy the affected cabinet gate.

## 5. Milestone 3 — link, diagnostics and performance

- Model the optical ring with deterministic timestamped messages, per-cabinet
  time and bounded transport queues. Test two racing cabinets and Wing War,
  discovery, reset, dropped peer, reconnect and coordinated restore during
  DMA. Only the host transports packets. Replay the same recorded inputs
  without sockets and match each cabinet's hashes. Keep steering firmware
  and feedback optional. Test logical outputs with a disconnected sink.
- Expose independent V60, DSP, 68000 and auxiliary CPU targets, breakpoints,
  bus traces, non-consuming FIFO/serial reads, list position, tile and
  palette views via the Arcade extension. Verify MCP inspection cannot
  change a hash. Keep shared commands off board-specific paths.
- **Budget proposal.** One frame allows 17.384 ms. On a named ordinary
  reference computer measure 600 steady frames of a synthetic heavy scene
  and each available target. Aim for p95 at most 8 ms for processors and
  scheduling, 6 ms for software video, 2 ms for audio and I/O, leaving
  1.384 ms margin. Report total p95 separately and sustained real-time
  rate. Profile in the host harness only. No wall clock, host floating
  point, random input or thread completion order influences core results.
- **Play options after Exact.** Candidates include batching spans between
  proven register deadlines and replacing bounded DSP instruction sequences
  with derived operations. Document the exact routine and guard in each
  module header. Guard on current instruction and machine state, pending
  transfers and event horizon. Fall back before any side effect on a miss.
  Never key a path by title. A profile can suggest work, never supply a
  result. Test identical inputs through both paths including guard misses,
  invalidation, interrupts and restore. Compare ticks, all chip state,
  writes, audio and pixels. Every shortcut must be switchable off.
- **Exit.** Exact remains the oracle. Target proved paths for Play. Any
  accepted path needs a recorded decision, named comparison granularity
  and outstanding proof. Bind any result-changing profile and inputs in
  identity. No approximate path is proposed. Demonstrate real-time Play
  without slowing guest clocks, losing frames or changing observable output.
  Verify link replay and optional feedback independently of performance.

## 6. Review and merge

This research change adds documentation and ledger entries only. Run the
architecture lint, unknowns check and whitespace check. Require a read-only
review of clean-room compliance, citations, shared chip boundaries and
milestone gates. Resolve blockers and require a passing GitHub Actions
[merge gate](../../process/MERGE-GATE.md) on the current merge with main.
Implementation awaits shared-chip scheduling.
