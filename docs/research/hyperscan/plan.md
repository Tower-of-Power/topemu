<!-- SPDX-License-Identifier: MPL-2.0 -->
# Mattel HyperScan implementation plan

**Proposal, 2026-12-27.** Target the North American K4386 first. The
[hardware dossier](README.md) contains the evidence, confidence ratings,
media identities and [physical questions](README.md#7-physical-questions).
The base surveyed is `dafd5a566`. All choices, timings and acceptance
tests here are proposed and **unverified**. Ticket keys are local to
this document. No epic, tag, ADR number, reference row or ledger range
is reserved.

**First useful result.** Boot through the parallel program window, see
the prompt with no disc, then let firmware find a project-authored
disc application. It must read both pads, draw a tile and a sprite,
stream a tone and change a synthetic card. That one program exercises
the same memory, interrupt and persistence paths as the five retail
games. The first retail test is X-Men because the pack-in exercises
the scanner, a save and the resident services together.

## 1. Ownership and dependencies

Follow [CONTRIBUTING](../../../CONTRIBUTING.md) and
`tools/arch_lint.py:8–77,208,681–696`. Each proposed crate declares
`package.metadata.top-arch`. Use only the foundation it needs from
`top-time`, `top-state`, `top-bus` and `top-cheats`. List the
additional workspace edges explicitly.

| Proposed crate | Layer and additional dependencies | Responsibility |
|---|---|---|
| `top-score7` | `chip`, none | Mixed-width decode, register file, pipeline, exceptions, cache, translation and restartable bus requests. No Sunplus peripheral addresses or board clock. |
| `top-spg290` | `chip`, none initially | SoC logic outside the CPU. Clock gates, MIU, interrupt controller, timers, DMA, PPU, TV, SPU, serial masters, GPIO and CD command/DSP interface. Expose requests, pins and completion edges. |
| `top-hyperscan` | `family`, `top-score7`, `top-spg290`, `top-disc`, `top-audio` as used | Compose the siblings. Own board decode, fitted RAM and ROM wiring, arbitration policy, controller endpoints, reader and tag, optical connections and analogue mix. Bind a future shared drive here if it is a chip. |
| `top-machine-hyperscan` | `machine`, `top-core`, `top-hyperscan` and any directly used chip, disc and audio crates | Own construction, resource table, kernel execution, identity, state layout, deterministic event admission and output cuts. Convert session inputs to board values above the chip layer. |
| Existing `top-systems` | Assembly facade | Re-export the assembly. Consumers above it keep the `top-core` dependency alias to `top-systems`. |

**No chip-to-chip edge.** A chip does not construct its CPU or a drive.
If the servo MCU, controller MCU or codecs warrant chips, make them
siblings wired by the family. Only pure, clockless algorithms belong
in a `library`. Compare the nibble decoder against
`crates/top-ima-adpcm/src/lib.rs:1–19` before sharing arithmetic.
Keep SPU framing and history with the SPU. The MPEG-1 library covers a
different standard (`crates/top-mpeg1/src/lib.rs:1–10`). Propose common
JPEG or MPEG-4 code only after vectors establish the required profiles.
No family containment, dependency on another console, new OS layer or
private host interface is justified.

**Model first.** Interpret S+core and execute the real firmware. Build
an authored reset image for CI. A fixed-PC firmware callback, loading
a retail executable into a prepared RAM snapshot, forced card success,
a guessed busy loop skip or a title-specific change of speed cannot
qualify the model. Follow [FAST-PATHS](../../process/FAST-PATHS.md),
[HACKS](../../process/HACKS.md) and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md).
Expose only Exact initially. All later profiles need a measured reason,
guards, a comparison harness and separate qualification.

## 2. Kernel survey

Checked the [#3062 epic](https://github.com/Tower-of-Power/topemu/issues/3062)
and kernel issue titles and states in the requested #3062–#3430 interval
on 2026-12-27. These are dependencies to coordinate, not issues taken
over by this plan. Recheck status and acceptance before each consuming
ticket. Open issues can already have useful code on main.

| Work and status | Use now | Decision or proof still needed |
|---|---|---|
| [#3063](https://github.com/Tower-of-Power/topemu/issues/3063), [#3065](https://github.com/Tower-of-Power/topemu/issues/3065) open | `DomainId` and `Time` in `crates/top-time/src/lib.rs:60–123,581–626`. Compare the fixed grid and changing divider in `crates/top-time/src/saturn.rs:1–31,55–100`. | Obtain family grid, machine tag, source IDs, timebase revision and epoch under #3063 before assembly. Qualify changes of rate against #3065 before runtime PLL changes, including posted deadlines. |
| [#3071](https://github.com/Tower-of-Power/topemu/issues/3071), [#3082](https://github.com/Tower-of-Power/topemu/issues/3082) open | `CycleStatus` distinguishes bus errors and open bus. Transactions hold waits, effects and retirement. `SharedBus` supports one held DMA grant. See `crates/top-bus/src/lib.rs:183–218`, `record.rs:98–141,173–215,280–298` and `arbitration.rs:1–80` in that directory. | Exercise pre-bus faults, refused slaves and resumable contested bursts. Bring missing fault context, stretch or multiple-grant support to those issues before depending on it. Keep service priority board-specific. |
| [#3352](https://github.com/Tower-of-Power/topemu/issues/3352) closed, [#3363](https://github.com/Tower-of-Power/topemu/issues/3363) open | `top-disc` already owns layout, sector evidence, Q, Mode 1/2, `DiscSet` and `Lid`. See `crates/top-disc/src/lib.rs:7–26,52–66`, `set.rs:1–12`, `iso9660.rs:114–165`. | Use synthetic sector arrivals for isolated servo tests. Coordinate spin, seek, speed, position, subcode and saved mechanics with #3363 before integrated drive qualification. SPG290 owns the command protocol and CD DMA. |
| [#3372](https://github.com/Tower-of-Power/topemu/issues/3372) open, [#3379](https://github.com/Tower-of-Power/topemu/issues/3379) closed | [ADR-0066](../../adr/0066-content-identity-and-media-list.md) and [ADR-0077](../../adr/0077-content-facts.md) separate content, location and catalogue facts. | Identify the disc by normalized evidence. Test container equivalence, changed subcode, no-disc start and ambiguous generic images. The changing card cannot name the title. |
| [#3401](https://github.com/Tower-of-Power/topemu/issues/3401) open | The firmware slot and folder search live in `crates/top-content/src/firmware.rs:355–378,1264–1304,1340–1416`. | Resolve the two roles in [§2](README.md#candidate-firmware-set) as a compatible set through the shared catalogue. Prove the required/optional status of internal ROM. Use explicit synthetic inputs before that decision. |
| [#3287](https://github.com/Tower-of-Power/topemu/issues/3287), [#3296](https://github.com/Tower-of-Power/topemu/issues/3296), [#3334](https://github.com/Tower-of-Power/topemu/issues/3334) open | Shared unit, socket and analogue events exist. See §4. | Qualify a scanner on the case, two independent analogue pads and unit reinsertion. Movie support is a separate dependency. A multitap, pointer and keyboard are unnecessary. |
| [#3388](https://github.com/Tower-of-Power/topemu/issues/3388) open, [#3393](https://github.com/Tower-of-Power/topemu/issues/3393) closed | [ADR-0071](../../adr/0071-large-states.md) for large blocks and [ADR-0069](../../adr/0069-session-clock.md) for any kept clock. | Benchmark 16 MiB under concurrent display, disc and CPU writes. Seed a calendar only if Q3 establishes one. No host clock in the board. |
| [#3188](https://github.com/Tower-of-Power/topemu/issues/3188) closed, [#3230](https://github.com/Tower-of-Power/topemu/issues/3230), [#3258](https://github.com/Tower-of-Power/topemu/issues/3258) open | [ADR-0063](../../adr/0063-video-frame-contract-views-interlace-rasters.md) provides fields, parity and mixed rasters. | Publish on TV scanout even if the PPU has not finished a new buffer. Use #3230 only if a distinct guest-post contract is demonstrated. Coordinate physical LED presentation with #3258. |
| [#3430](https://github.com/Tower-of-Power/topemu/issues/3430) open | Family debugger extension points exist (`crates/top-host-api/src/debug/family.rs:1–20`). | Export logical PC, translated address, physical target, internal cache hits and DMA origin. Request shared watchpoint support if needed. |
| [#3103](https://github.com/Tower-of-Power/topemu/issues/3103), [#3122](https://github.com/Tower-of-Power/topemu/issues/3122) open | Exact interpreter and serial raster are the comparison path. | Later Play proposal only. Require precise exits, alias-aware invalidation and a supported interpreter fallback. No private JIT. |

**Remaining epic rows in range.** Closed #3064, #3092, #3112, #3205,
#3302 and #3316 need no reopening. Use the existing layer rules.
Open #3134, #3167 and #3175 cover rendering acceleration or 3D work
outside the initial software raster. No evidence currently requires
cartridge slots (#3280), a pointer (#3321), keyboard (#3341), ARM
(#3408), replacement OS (#3417) or inter-machine link (#3424).
The two controller sockets and the scanner are local peripherals.

## 3. Time, effects and state

**Working grid for #3063.** Propose 127,008,000,000 ticks/s, chosen
for integral periods of the nominal CPU, television, CD and output
sample clocks. This is a unit of time, never an instruction loop rate.
The oscillator assumptions come from [README §1](README.md#1-board-and-processor).
Do not claim the grid as an assigned ID.

| Edge | Proposed ticks |
|---|---:|
| 27 MHz / 54 MHz / 108 MHz / 162 MHz | 4,704 / 2,352 / 1,176 / 784 |
| 67.7376 MHz / 33.8688 MHz | 1,875 / 3,750 |
| 1× / 2× / 8× CD sector | 1,693,440,000 / 846,720,000 / 211,680,000 |
| CD-DA pair / canonical 48 kHz stereo pair | 2,880,000 / 2,646,000 |
| Candidate NTSC / PAL field | 2,118,916,800 / 2,540,160,000 |

- Carry exact integer phase for independent 13.56 MHz, 32,768 Hz and
  nonintegral PLL ratios. For example 113 carrier cycles span 1,058,400
  ticks and 16 slow ticks span 62,015,625 ticks. Compare fractional
  instants before alignment to the receiving clock. Never round a
  period repeatedly. Verify the phase after one second and across
  irregular cuts. If common timestamps must expose finer ordering,
  resolve the second-domain rule in #3063.
- Use checked wide products, a `u64` timeline and an exclusive horizon
  with at least one second of headroom after bounding the longest step.
  The nominal grid spans over 40,000 hours. A new divider takes effect
  on a specified edge. Preserve elapsed phase, already granted bus
  effects and independent CD/RTC clocks. Recompute pending deadlines
  from remaining work. Test switch, gate, wait for lock and resume.
- **Proposed tie order, Q3/Q8.** Run the half-open interval up to the
  cut. At the next included edge admit external changes in recorded
  order, commit previously granted effects once, advance due device
  transitions, settle level IRQs, sample eligible CPU inputs and
  arbitrate new requests. A previously sampled value stays latched.
  Test a card removal coincident with program completion and a timer
  clear coincident with reload. Ratify the order with traces.
- Never cross the earliest CPU sample, bus effect, timer, video latch,
  DMA beat, DAC event, servo, I²C or reader deadline. A waiting CPU
  releases unrelated work. For a closed transaction require
  `request ≤ grant < effect ≤ end`. An open wait has neither effect
  nor end. After a restore between effect and retirement a store or
  read-to-clear must not happen twice.

**Worked check.** A 2× sector and 320 output pairs span 846,720,000
ticks. With the first pair and sector each due one period after zero,
a cut at that tick has admitted 319 pairs and no sector. The next
tick includes both events. Compare whole, partitioned, observed and
restored runs. A payload fault must follow the host `MediaFault` path
when the provider fails, distinct from a guest-visible damaged sector.

**State from the first assembly.** `Composition` requires `Stateful`
(`crates/top-core/src/exec.rs:277–291`). Save pipeline and halfword
position, exception and cache state, write buffer, local stores, bus
ownership and outstanding operations, clocks and remainders, controller
and reader transactions, card working image, DSP state, lid and sector
cursor, partial DMA, scanout and PPU latches, voice predictors, sample
phase and partial mix. Bind the board, firmware roles, disc set,
timebase revision and execution profile. Check identities, sizes and
deadlines before mutation. Keep external firmware and disc bytes out
of snapshots. Host queues, file paths and generated native code stay
outside the machine.

Use `PowerOn::page_byte` for SDRAM
(`crates/top-state/src/snapshot/file/mod.rs:182`). Its 4,096 pages of
4 KiB must track dirty writes from every master, including split and
wrapped transfers. Append the family layouts to `schemas/hyperscan.lock`,
shared-chip layouts to `schemas/shared.lock` and identity vectors to
`crates/top-systems/tests/standalone_ids/hyperscan.rs`. Bump chunk
versions or the behaviour epoch for subsequent incompatible changes.
Measure state size, dirty pages, save/load latency and rewind memory per
ADR-0071. Hold run-ahead and rollback above 4 MiB until qualified.

## 4. Card persistence and movies

Use [ADR-0065](../../adr/0065-controls-pointers-and-vibration.md),
[ADR-0070](../../adr/0070-save-media.md) sections 2.2–2.7 and 2.10–2.11
and [ADR-0042](../../adr/0042-movie-container.md). The reader is
fixed. Its removable tag is a **unit**. Three identities must stay
distinct.

| Identity | Lifetime and check |
|---|---|
| RFID UID, game and card identifiers | Guest-visible bytes in a validated 120-byte unit. Two copies of a character may carry different progress. |
| Host unit tag | Stable across writes. Persist the tag in the socket chunk, zero for empty, outside the fixed machine fingerprint. |
| Image digest | Identifies the contents supplied for a particular insertion. Validate against the session shelf. The original import is never modified. |

1. **Declare.** Use root `DevicePath` ports 0 and 1 for the pads,
   2 for the reader, with empty socket tails. Declare `SaveOwner::Unit`,
   `SaveSize::Fixed(120)` and `SaveForm::Raw`, no clock part and no
   automatic card. Map ten buttons and two absolute axes per pad
   through `DeviceControls` and `Device` inputs.
   Keep the guest serial sample latches separate from host input levels.
2. **Place and remove.** Validate the path, unit, image, size, ownership
   and protection before admission. Import locally, shelve the bytes,
   then send `Insert` with the unit tag, image digest, protection and
   zero seconds away. Remove with `Attach` device zero. Use distinct
   cuts for a displayed lift and replacement. Firmware observes the
   absence and supplies any retry. Reject a second seat claiming the
   same unit. Keep `DiscIndex` for discs.
3. **Write.** The guest operates on the working image. Save the active
   request, address, data, field state, reply bit, programming deadline
   and commit flag. Never transfer an unfinished command to another
   tag. Q8 must settle when a write becomes durable on removal. Test
   both sides of that edge on synthetic units. Confirm only at committed
   cuts, hand the image to `SaveSet` and retain the lock until the
   disk acknowledges the last write. Reinsertion uses the newest
   session copy even while a write is pending.
4. **Restore.** A unit change ends rewind history. On load reject
   absent, extra or different unit tags before any change. With the
   same tag but divergent confirmed data, restore detached and offer
   explicit keep or export. Failed writes and detached status follow
   the unit, including after ejection. Rewind, verification and
   speculative execution must never publish speculative data.
5. **Record.** The current movie driver refuses `InsertUnit` while
   recording. Keep that refusal until ADR-0070 step 13 under #3287.
   At power-on, bind each present unit's tag in `boot` as `unit@<path>`.
   If its contents differ from its declared first image, include the
   starting bytes, role and SHA-256 in `durable` for replay from power-on
   (ADR-0042 §2.4, ADR-0070 M1 and M3).
6. **Replay swaps.** Keep file paths and card bytes out of swap events.
   Replay admitted events in order. ADR-0070 M4 permits removing and
   reinserting the initial unit using the latest image reconstructed
   on the session shelf. A seek while it is out starts at the last
   anchor with the unit in. Refuse to record insertion of a new card
   absent at the start. Recording a character-to-modifier swap needs
   a shared movie contract for additional images and seeking. Live
   swaps can ship independently.

**Imported cards only.** At the surveyed base,
`crates/top-runtime/src/save_units.rs:53–86` requires a fixed size and
`FirstImage::Fill`. The driver can fall back to those fill bytes when
it has no image. A uniform fill cannot stand in for a provisioned tag.
HS02 must agree with #3287 on how to express an import requirement in
`SaveDecl::first` and the shared unit picker. Keep the socket empty
until an import succeeds. Refuse a missing or invalid unit before
insertion. If this requires a new shared contract, land it before
HS19. Synthetic units remain available to the session tests.

The following source locations are at the surveyed base.

- `crates/top-host-api/src/controls.rs:1–44`, `saves.rs:1–71`,
  `lib.rs:399–437,808–836` and `wire.rs:581–596`. Device, Attach and
  Insert already have wire tags 42, 43 and 46.
- `crates/top-session/src/save_set.rs:230–380,403–473,544–596,932–1056`.
- `crates/top-runtime/src/family.rs:151–165`, `save_names.rs:145–173`,
  `driver.rs:1190–1228,1834–1860` and `movie/deck.rs:18–21,228–242`.
  Compare the controller and unit declarations and tests in
  `crates/top-runtime/src/family/psx.rs:20–77,281–300`.

## 5. Proposed tickets in dependency order

Each ticket includes deterministic positive, negative and restore cases
where applicable. Put device specifications in `//!` headers with
numbered behaviour, ledger links and pinned file/line or manual/page
references. Use the [clean-room](../../process/CLEAN-ROOM.md) confidence
levels `official`, `hw-measured`, `consensus`, `single-source` and
`unknown` in device specs. Omit unknown fields from ADR-0077 facts.
All ordinary CI fixtures are authored source or synthetic data.

### M0 — Evidence and contracts

| Key | Needs | Deliverable and completion test |
|---|---|---|
| HS01 | — | Recheck pins and licences, propose the reference order in [README §8](README.md#8-references), obtain review and reserve a ledger range. Update `tools/similarity_references.toml` in the same future PR as any approved baseline table change. File separate Q1–Q10 questions with resolving tests under the [ledger rules](../../unknowns/README.md). Never regenerate the index. |
| HS02 | HS01 | Obtain a family ADR and #3063 allocation. Freeze family key, board, v1 grid, tie rules, source and resource paths, profile, RAM fill, firmware roles, no-disc identity and the import policy in §4. Decide the digital video output rule below. Show worked edge, state and media examples and settle shared gaps in §2 with the guardian. |
| HS03 | HS02 | Add the agreed timebase and identity foundations. Test all nominal ratios in §3, overflow, interrupted clock changes and unchanged decoding of existing domains. Add authored diagnostic source and trace fields including confidence and oracle revision. |

Under ADR-0063 §6, bind the video `SourceId` to the digital output.
For a 24-bit output use `PixelLayout::Rgb888` across modes and specify
RGB555/565 widening, YUV conversion, fade order, rounding and blanking.
If Q6 establishes native 16-bit output, use a sample-only tag with its
own decoder instead. Test the chosen mapping on component ramps and
blank intervals before freezing the first field digest.

**Exit.** An independent reviewer can predict the two events at the
worked cut and distinguish a provisional peripheral result from a
hardware observation. No commercial data is required.

### M1 — Processor, board and first fetch

| Key | Needs | Deliverable and completion test |
|---|---|---|
| HS04 | HS03 | Build `top-score7` decode and integer execution. Exercise all P-bit combinations, T outcomes, upper-half targets, branch links, flags, multiply/divide and count loops. Report PC and width at the first difference. |
| HS05 | HS04 | Add memory operations, privilege, precise faults, interrupts, return and cache visibility. Differential tests cover stalled fetch, unaligned combine, nested exceptions, same-line DMA, drain and invalidate. Keep #3071 fault provenance through restart. |
| HS06 | HS03 | Build `top-spg290` clocks, timer modes, watchdog, priority and GPIO registers. Assert timer and video simultaneously, clear one, switch clock and restore inside a reload. |
| HS07 | HS05, HS06 | Compose `top-hyperscan` with ROM selects, SDRAM and MIU arbitration. Exercise mirroring, byte lanes, waits, a DMA collision and a failed access without target mutation. Execute authored reset code through a RAM handoff and a timer handler. |

**Exit.** The synthetic board reaches the expected PC after interrupt
return, with identical registers, memory and bus order at arbitrary
partitions. Resolve the asymmetric decode and disclose timing gaps.

### M2 — Picture, sound and disc boot

| Key | Needs | Deliverable and completion test |
|---|---|---|
| HS08 | HS07 | Add framebuffer scanout, TV timing, pointer handoff, parity, blank and coordinate IRQ. Compare field hashes for alternating buffers, writes at the boundary, mode changes and a stalled producer. |
| HS09 | HS08 | Add tile, bitmap, sprite and blending paths, per-line effects, compression and palette traffic. Compare pixels and memory requests for equal depths, flips, transparency, the last sprite and overlapping DMA. |
| HS10 | HS07 | Add SPU channels, FIFO and audio DMA. Use impulse, ramp, loop, stop/restart and predictor vectors. Verify half/wrap IRQ, stereo order, saturation and resampling across an arbitrary cut. |
| HS11 | HS07 | Add the servo interface and CD DMA with #3363 mechanics. Independently test programmed frame size, extra bytes, ring wrap, Q and data synchronization, count IRQ, read-to-clear, lid during seek, CD-DA and read errors. Test the synthetic ISO root via firmware. |
| HS12 | HS09, HS10, HS11 | Assemble `top-machine-hyperscan` through `top-systems` with resource table, `Stateful`, initial schemas and identities from §3. Publish one canonical field per TV field with parity, the HS02 layout and 48 kHz stereo. Round-trip a partial raster, live DMA and partial CPU cycle. |
| HS13 | HS12 | Boot empty and with an authored disc. Compare prompt, TOC, program entry, first field and first nonzero audio. On a media host trace real firmware initialization and resident services. Report the first different event, including unresolved internal-ROM access. |

**Exit.** CI boots an authored program through the emulated sector
path. An optional retail firmware result needs independent identification.
Synthetic success alone earns no claim for Mattel firmware.

### M3 — Pads, scanner and session

| Key | Needs | Deliverable and completion test |
|---|---|---|
| HS14 | HS12 | Connect both serial pads. Verify checksum after interleaved addresses, axis endpoints, button chords, repeat, missing pad and polling with interrupts masked. Restore between bytes. |
| HS15 | HS12 | Implement reader GPIO and card timing. Check absent tag, request/identify, single and full reads, parity, CRC, erase/write, set-only writes, locks, timeout and removal during every transaction phase. |
| HS16 | HS14, HS15 | Amend schemas and identity tests. Implement `CoreSession` in `top-session` with `DeviceControls`, in-memory `SaveSet`, shelf and cut-stamped unit changes. Write to A, lift, place B, then reinsert A. Check each working image and reject wrong-card states atomically. |
| HS17 | HS13, HS16 | Exercise the synthetic program through the session and optional X-Men and IWL flows on a media host. Compare idle and two-pad traces, in-memory saves before and after a scan and modifier replacement. No player-specific scanner or implicit persistence on pause. |

**Exit.** A two-card session preserves both units independently in
memory across swaps and restores. Disk persistence and the movie
driver enter the tests with the runtime in M4.

### M4 — Launch, debugging and qualification

| Key | Needs | Deliverable and completion test |
|---|---|---|
| HS18 | HS17 | Resolve #3401 sets and #3372 identity, register `crates/top-families/src/family/hyperscan.rs` and the content facts. Test missing, conflicting, wrong-region and unknown firmware, no disc, ambiguous ISO and two revisions under renamed paths. Include locale and family snapshots with registration. |
| HS19 | HS18, §4 import contract | Provide `FamilyRuntime::starts`, `prepare`, `RuntimeSession`, `SaveDecl` via `saves()` and unit slots in `crates/top-runtime/src/family/hyperscan.rs`. Exercise `Launch::Family` and headless `top-run --family hyperscan`. Report missing roles through `FirmwareFault::Missing`. Test pad bindings, import refusal, cancelled removal, reinsertion before disk acknowledgement, write failure, retry and cold restart with both units. |
| HS20 | HS19 | Test the shared movie driver through the runtime. Verify the current insertion refusal, then same-unit replay, seek, state load and digest comparison when ADR-0070 step 13 lands. Disclose recorded swap limits in the UI and test report. Keep multi-card recording behind the shared format decision in §4. |
| HS21 | HS16 | Register `crates/top-host-api/src/debug/family/hyperscan.rs` and session accessors. Display raw and decoded PC, cache, IRQ, bus grants, timing, scan position, CD cursor, voice and reader phases. Verify a status inspection has no acknowledge side effect. Keep commands off `Probe` and `WorkspaceCommand`. |
| HS22 | HS12 | Resolve Q6/Q7 image paths. Implement the applicable JPEG/MPEG engine modes using authored vectors and register-driven memory transfers. Check dimensions, buffer overlap, malformed input, completion, stalls and resume. Document remaining silicon-only features and any impact before claims. |
| HS23 | HS20, HS21, HS22 | Run the [software matrix](README.md#6-software-census) per independently identified edition, plus synthetic regression, state, movie, rewind and `top-bench` workloads. Report measured Exact speed and memory pressure, and one result per milestone and edition. |
| HS24 | HS23, optional | If measured performance warrants it, propose #3103/#3122 cached interpretation first. Stop at deadlines, IRQ, fault, watchpoint, MMIO or clock change. Invalidate by guest-visible instruction changes including DMA, aliases, maintenance and restore. Compare against Exact before considering a shared recompiler backend. |

For HS18–19 follow [ADR-0064](../../adr/0064-family-declaration.md).
Use the collected family files, including `apps/top-app/src/family/hyperscan.rs`
only for family-specific surfaces. Keep strings in
`locales/<lang>/hyperscan.ftl`, sync and lint translations, and cover
both runtime and desktop family snapshots. Relevant examples are
`crates/top-runtime/src/family/odyssey2.rs:65,176–246`,
`crates/top-runtime/tests/family_tables.rs:125–171` and
`apps/top-app/src/desktop/family_tables_tests.rs:125–186`.

**Exit.** Report boot, input, card read, confirmed write, cold reread,
video, audio, restore and replay separately. A title screen is a boot
result. A missing hash, physical capture or movie capability is an
explicit coverage gap. Run media-dependent tests only on an authorized
host. Keep hashes, counters, timings and first divergence in reports.
Exclude game, firmware, card, memory and extracted assets from commits,
issues, logs and CI artifacts.

## 6. Risks and owners

| Question | Risk | Owner and resolving evidence |
|---|---|---|
| Q1, Q2 | High. Wrong halfword, stale instruction or wrong boot mirror prevents a meaningful trace. | HS04–07. Compare author-written PC/effect vectors, cache maintenance and alias tests on an identified board. |
| Q3 | High. An arbitrary instruction cost can make the scanner appear to work while all deadlines drift. | HS03, HS05–07. Measure PLL, IRQ and bus edges under load. Keep the CPU and peripheral timelines independently testable. |
| Q4, Q10 | High. An incomplete image or wrong revision can masquerade as a CPU bug. | HS13, HS18, HS23. Require independent digests, boot-source evidence and a per-revision result. |
| Q5 | High. Incorrect seek, ring stride or count can corrupt RAM or hang a loader. | HS11. Compare command, sector, memory and IRQ traces on synthetic and identified discs. |
| Q6, Q7 | Medium to high. Correct screenshots can hide wrong field order, audio pacing or unmodelled transfers. | HS08–10, HS22. Compare parity, scanline and sample hashes and completion times with test patterns. |
| Q8 | High. Wrong card identity or removal order can overwrite progress or break replay. | HS15–17, HS19–20. Validate protected bytes and every write boundary, refusal and restore with disposable units. |
| Q9 | Medium. A working menu can hide incorrect second-player or analogue behaviour. | HS14, HS17. Compare both ports and latency under repeated polling. |
| #3388, #3103, #3122 | High cost at 108 MHz with a changing 16 MiB working set. | HS23–24. Publish the workloads and measurements before requesting faster profiles. Exact remains available. |
