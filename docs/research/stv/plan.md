<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega ST-V implementation plan

- 2026-12-29 · Proposed Arcade driver `stv` · [hardware study](README.md)
- Audit of [main at 2e19e69f4257be9a15838d8b08dcaac3ed11185d](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d).
  Source paths below are relative to `crates/` at that revision.
- [U-6040..U-6079](../../unknowns/RANGES.md). This proposal allocates
  no board number, source ID, chunk tag or dependency. BIOS boot, game
  execution, hardware accuracy and speed are **unverified**.

**First playable target.** Run a project-authored diagnostic through
the shared board, then a verified regional BIOS and Test menu, then a
single plain word-wide cart such as Cotton 2. That order tests the
firmware, dual CPUs, SCU and video before introducing the ambiguous
IC13 aliases. Require retained settings, coin and sound operation before
claiming play. Test the odd-lane case separately with a matching US
Die Hard Arcade setup. Neither target needs optical media, printing or
a protected stream.

## 1. Decisions and ownership

| Decision | Proposal |
|---|---|
| D1 | Follow [ADR-0075 §§1–3](../../adr/0075-arcade-family.md). Append `BoardId::Stv`, key `stv`, and one closed `ArcadeMachine` arm. Each set selects hardware and wiring. Keep `Family::Arcade`, `System::Arcade`, `ARCD`, the existing entry points and `arcade.ftl`. |
| D2 | Use `top-saturn` as the existing kernel-free family that supplies the shared board. Move only reusable execution and field logic down from the Saturn machine. Keep ST-V endpoints in `top-arcade-stv`. The two machines provide the concrete wiring. |
| D3 | Preserve the [Saturn plan](../saturn/plan.md) D1–D9 and D14–D15 for shared silicon subject to [ADR-0056](../../adr/0056-saturn-family.md). The console's original scope excludes arcade products. Its firmware selection, disc bundle, pad, state and session remain local. |
| D4 | Model a non-PAL board with an independent SMPC area, IC8 revision, installed slot population and harness. Boot the firmware from reset. No retail firmware selection, forced territory, credit injection or menu shortcut. |
| D5 | The cabinet owns settings, clock and observed backup memory. A cart owns its sockets and any stream state. Replacing a cart at power-off differs from firmware selecting an installed position. |
| D6 | Follow [clean-room policy](../../process/CLEAN-ROOM.md). Use the Saturn references for common timing, Sega's service manual for the cabinet and the explicit provisional choices in the study for gaps. Record each comparison pin and mark single-source tests. |

Before changing a contract shared across families, review an ADR with
the Saturn and Arcade maintainers under [CONTRIBUTING](../../../CONTRIBUTING.md).
Coordinate the variable-field and multi-save work with
[Atomiswave](../atomiswave/plan.md) and [NAOMI](../naomi/plan.md).
The 315-5881 device may have another host on NAOMI. Its A-bus mapping
belongs here. No dependency on another research plan landing first.

## 2. Reuse audit

### 2.1. What exists on main

The [Saturn crate map](../saturn/plan.md#crate-map) describes intent.
In this revision the chip implementations exist, while the actual
board runner and most device wiring live in the machine. An empty
disc launch still constructs a CD block. The cartridge reads in that
runner still return ones.

| Source and line range | Keep | Change or test |
|---|---|---|
| [top-saturn](../../../crates/top-saturn/src/lib.rs) `lib.rs:14–18,83–99`, `Cargo.toml:12–22`, `profile.rs:17–64` | Family with map, costs, wiring, backup cells, timing, console helpers. SCU and SMPC are existing direct hardware dependencies. | Make SCU/VDP2 versions (currently 4/0), command periods, area and raster explicit constructor inputs. Keep retail firmware hashes, disc area and controllers outside the common constructor. |
| [Decode](../../../crates/top-saturn/src/map.rs) `map.rs:33–45,63–104,135–166`, `bus.rs:113–174,195–293`, `wiring.rs:15–70` | 27-bit mask, lane order, CPU/B-bus occupancy, ASR0 halves, interrupt routing. | Intercept 00400000 on the CPU side and the sound expansion range **before** folding. Treat CS2 as a selectable endpoint. Preserve requested mask on narrow SCU reads. |
| [top-sh7604](../../../crates/top-sh7604/src/master.rs) `master.rs:32–108,585–711,851–916`, `dma.rs:115–136,501–545` | Two instances, separate continuation, fill beat, TAS, on-chip DMA, capture and sleep. | Keep `ProcessorTime` local. Preserve `SH2_TICKS` and convert in the board. No ST-V mode or changes to 32X timing in the CPU. |
| [top-scu](../../../crates/top-scu/src/dma.rs) `lib.rs:160–206`, `dma.rs:9–50,113–165,360–400` | IRQ priority, transfer legality, three levels, aligned long reads, split writes, DSP. | All initiators must share the same transaction path. `DmaBus` has synchronous reads. Reserve device service before a destructive read. Check failure before any source effect. |
| [top-smpc](../../../crates/top-smpc/src/port.rs) `lib.rs:166–179,279–345,351–368`, `port.rs:17–82` | Command timing, status, RTC, IOSEL/DDR resolution, `Ports::pins`, refresh and external latch. | Provide a persistent pair of ports with board time. Connect DO, sound and slot selection. Do not feed joystick reports into INTBACK. |
| [VDP1](../../../crates/top-vdp1/src/lib.rs) `lib.rs:610–700`, [VDP2](../../../crates/top-vdp2/src/raster.rs) `lib.rs:109–146`, `raster.rs:150–208` | VRAM, draw/display distinction, line and field edges, V-blank predictions and counters. | Keep timing common. Check command cost (U-4812), line latches and unsupported composition before using a picture as an oracle. |
| [SCSP](../../../crates/top-scsp/src/lib.rs) `lib.rs:869–944`, [top-m68000](../../../crates/top-m68000/src/engine.rs) `engine.rs:617–665,1921–1946` | SCSP sample/DSP, reset, external sample pair, CPU held at power-on and cycle execution. | Keep CPU and SCSP as siblings. Wire PDR2 reset, upper RAM response and sound CPU acknowledge policy at board level. No absent CD source. |
| [top-eeprom-93c46](../../../crates/top-eeprom-93c46/src/lib.rs) `lib.rs:6–50,73–108,123–164,188–280` | X16 geometry, big-endian durable block, pins, shift state, protection and deadline APIs. | Its 5 V profile starts programming on the final clock. The AK reference waits for deselection and expects a leading low bit (study §4). Parameterize framing and start edge, preserving existing consumers. |
| [top-time](../../../crates/top-time/src/saturn.rs) `lib.rs:102–116,154,172,201–220`, `saturn.rs:30–125`, `arcade.rs:7–54` | Integer NTSC period values, phase math and horizon. | Arcade time is tag 28. Saturn tag 22 and its domain assertions cannot cross the boundary. Share period values independently of timestamp constructors. |

### 2.2. The execution boundary

All paths in this table are under
[top-machine-saturn/src](../../../crates/top-machine-saturn/src/).

| File | Reusable mechanism | Coupling to remove or leave in the wrapper |
|---|---|---|
| `machine.rs:8–39,75–96,165–211,284–328,445–570,588–684` | Ranked issue, arbitration, pending retry, locked TAS, slave control, NMI and scheduling horizon. | Separate the pair and device stepper from launch `Parameters`, pad API and fixed instance paths. |
| `processor.rs:82–122,134–225,287–313,327–361,539–718` | Local time, origin before/after clock change, pins, SH-2 execution and transfer adapter. | Replace fixed Saturn timestamp construction at line 182. Retain origin history and a delayed second change when either CPU trails. |
| `devices.rs:65–118,151–316,358–390` | Memory access, lane masks, split words and control effects. | `Hardware` owns `CdBlock`, hard-wired backup paths and field storage. CS0/1 reads return FFFF, writes fall through. Pad instances are rebuilt on demand. Replace all three paths, including reset and refresh. |
| `devices.rs:320–351,403–499,501–648,687–777` | SCU transfers, raster, sound, SMPC, timers, DSP, deadlines and bus costs. | Remove unconditional CD state and gate external IRQ 0, SMPC CD and sound actions, status inputs and deadlines by board wiring. DSP calls memory directly, outside the channel adapter. |
| `sound.rs:14–36,138–226,322–418,428–498`, `audio.rs:46–110` | Sound reset and IPL receiver, autovectors, bus waits, native sample history and 48 kHz resampling. | Inject time domain in receiver, drive, sample and bus assertion. The console posts indefinitely above 1FFFFF. Keep its missing-ack path separate from ST-V. Shared RAM contention remains U-4844. |
| `video.rs:4–22,46–72,108–156,175–338,341–392` | VDP2 cut prediction, capture of native rows, blank versus black, parity, composition and audio drain. | Factor out the raw capture and predictor. Keep `System<Saturn>`, owner token, recovery, source ID and run entry point in the machine. The mixer rejects some colour, rotation and frame shapes. |
| `run.rs:80–140,142–193,306–344`, `state.rs:35–42,81–203,294–422,466–530,564–714` | Event loop semantics, scalar validation, block iteration and restore invariants. | Keep firmware verification, media faults, disc identity, SATN, SABD v8, historical migrations and `System` methods retail-only. Do not embed a Saturn savestate in an Arcade chunk. |

### 2.3. Minimal dependency graph

Arrows are permitted dependency directions proposed for implementation.
The machine joins sibling families. No new containment edge is necessary.

~~~text
top-runtime, top-session, top-content -> top-systems
top-systems -> top-machine-arcade, top-machine-saturn

top-machine-saturn -> top-core, top-saturn, top-cdblock, top-disc
top-machine-arcade -> top-core, top-arcade, top-saturn, top-arcade-stv

top-saturn (family) -> top-sh7604, top-scu, top-smpc, top-vdp1,
                       top-vdp2, top-scsp, top-m68000
top-arcade-stv (family) -> top-eeprom-93c46, later stream and I/O chips
~~~

Only relevant edges shown. Add actual Cargo dependencies and permitted
metadata together, including SCSP and any required foundation crates.
A family can run chips. A library cannot own this bus or schedule.
Neither arcade family imports the other or the Saturn family. No machine
depends on another machine. In the Arcade machine, wrap the ST-V endpoint
in a local type implementing the shared board's interface. This also
avoids an orphan implementation between external crates. Adapt pin
values through a local ports wrapper, without putting a dependency on
SMPC into an EEPROM chip.

1. **Freeze witnesses.** Capture common synthetic boot, cache-through
   and fill, competing writes, NMI, slave release, DMA, TVMD change,
   audio and state witnesses. Include a retail disc fault and controller
   read. Compare before and after each move.
2. **Lift the board.** Move local clock conversion and pins first, then
   ranked issue, common memories and device events, sound pair and raw
   field capture. Pass clock periods, time constructors, chip versions,
   memory paths and a concrete endpoint type. Keep the existing retail
   machine as owner of kernel policy, codecs and host-facing methods.
   Project common scalars into the historical field order, including
   retail pad and CD fields. Test old state loads before ST-V lands.
3. **Isolate pins and selects.** The board decodes common regions and
   supplies the endpoint with initiator, physical address, width,
   byte enables, data, tick and read/write intent. Distinguish probe,
   grant and commit. Supply independent inspection reads. Resolve pin
   changes once per timestamp, including direction-only writes. Return
   pending actions to the common runner after the chip borrow ends.
   Re-evaluate the next deadline and IRQ levels on every committed change.
4. **Fit both endpoints.** Retail supplies CD commands, IRQ, media,
   pads and existing empty slot. ST-V supplies absent CS2, slot mux,
   cart, I/O, EEPROM, cabinet reset wiring and clock seed. Suppress
   both CD scheduling and state when absent. In `devices.rs:548–571`
   the retail runner passes cartridge code zero and derives CD reset
   from drive state. Pass both through the endpoint instead. Verify
   OREG8–11 independently of slot selection (U-6040). Never specialize a shared
   chip on a title. Use one concrete instantiation per wiring, with
   observers outside the hot scheduler.

## 3. Arcade integration

### 3.1. Board, firmware and sets

**Audit.** [top-arcade](../../../crates/top-arcade/src/driver.rs)
`driver.rs:9–42,82–154`, `romset.rs:17–96,117–145,260–332,346–508`,
[top-content](../../../crates/top-content/src/arcade/mod.rs)
`arcade/mod.rs:81–112,133–179,261–319,384–522`,
[top-runtime](../../../crates/top-runtime/src/family/arcade.rs)
`family/arcade.rs:141–211,335–405` and
[top-machine-arcade](../../../crates/top-machine-arcade/src/drivers/mod.rs)
`drivers/mod.rs:50–116,123–249`, `run.rs:20–127,176–204,354–387`
already supply the registry, archive resolver, board dispatch and
exclusive-cut output runner.

- Put recipes in `top-arcade/src/romset/stv.rs`, the adapter in
  `top-machine-arcade/src/drivers/stv.rs` and registrations in
  `drivers/mod.rs`. Extend game, parameters, now, inputs, reset, saves,
  picture and advance arms. Use one board master in the existing resource
  table. Inside it run the common arbiter. Use the existing facade, host
  whole-set import and `Launch::Family`. Family debugger additions go
  in `top-host-api/src/debug/family/arcade.rs`.
- Register `stvbios` as auxiliary and a distinct no-cart diagnostic.
  Start with one validated BIOS per recipe. Select one alternative
  **before** constructing the layout when adding revisions. All IC8
  alternatives target zero. The resolver keeps duplicate local loads,
  so declaring them together would require every image and overwrite
  earlier choices. Keep archive lookup under the original BIOS name.
  Do not let a shared firmware signature identify a game.
- Give IC8 and each slot a distinct `RegionId::Other`, plus
  `NvramDefault` if a verified initial image is required. Carry separate
  descriptors for socket population, selects, stream variant, panel
  and auxiliary devices. Use `bios_sets`, `device_sets`, clone `parent`
  for compatible inherited layouts and `archive_parent` for search alone.
  Retain missing, optional, bad and undumped distinctions. No disc
  declaration on the standard board.
- Verify size, CRC32 and SHA-1 even for renamed members. Preserve
  whole-set roles through prepare. Check `assembled_from`, lengths,
  socket overlaps, region digest and variant before construction.
  Test directories, ZIP, 7z, split, non-merged and merged layouts,
  default parent and explicit `arcade_set`. A recognized incomplete set
  should report the failed requirement. A recognized unsupported device
  stays inventory-only.
- **Lane trap.** In `romset.rs:414–448`, `Byte16High` adds one, so
  supply even base zero for odd IC13 bytes. Use `Word16Swap` once for
  the specified word dumps. `Reload` rewinds but retains the head's
  scatter operation (457–489). Represent a packed alias with a separate
  `Raw` load of the same verified member. Ensure one member can satisfy
  repeated sockets and a clone replaces all linked views. Test a
  three-byte authored pattern at 1,3,5 with FF neighbours and at three
  consecutive addresses in the packed view.
- Keep immutable bytes shared outside rewind slots. Four full apertures
  total 192 MiB before firmware or working memory. Measure archive peak,
  launch copies, state sizes and retained memory independently.

### 3.2. Inputs and saves

**Audit.** `top-arcade/src/cabinet.rs:7–55` has four active-high
players and a switch byte. `top-session/src/arcade/devices.rs:36–98`
declares controls. Convert polarity once at the board edge. Map player
bits 4–6 to A/B bits 0–2 and bits 1,0,3,2 to 4–7. Route Start to
C4/C5. Map Coin1/2, Test and Service1 to C0–3. Preserve a distinct
select and pause input. Use F for buttons 4–6 or P4, with E for P3.
Add typed extensions for matrix contacts, relative counts, beam samples
and cabinet outputs following `top-machine-arcade/src/run.rs:220–246`.
Feed recorded levels before reset for factory Test. Use no invented
DIP bank for firmware settings.

**Persistence path.** [ADR-0070](../../adr/0070-save-media.md),
`top-arcade/src/nvram.rs:4–18`, `top-machine-arcade/src/drivers/mod.rs:171–187`,
`run.rs:48–57`, `top-session/src/arcade/mod.rs:35–59,115–158,267–306,427–460`,
`top-runtime/src/family/arcade.rs:40–65,417–480` and
`family/arcade/cps3.rs:57–130`.

1. Declare the 128-byte X16 EEPROM **first** as `Eeprom93c46`.
   On the one-save path `cabinet_save` picks declaration 1, runtime
   attaches exactly 128 bytes and passes them as `kept`. Export those
   committed bytes through `ArcadeMachine::nvram()`. Return no second
   EEPROM from `eeprom()`. The extra argument to `from_game_with_eeprom`
   is currently Model 1-only. Avoid registering the same SaveId twice.
2. For the full board add explicit ST-V multi-save attachment before
   claiming bookkeeping. Follow the CPS-3 pattern. The generic boot
   mounts only the first entry and declaration 0 is fixed at 256 bytes.
   Append dedicated 32 KiB backup and clock declarations as needed.
   Load, name, detach, enumerate, confirm and restore each independently.
   Preserve EEPROM as the primary expected save. Start with per-content
   isolation, with one shared cabinet across all installed positions.
   A persistent cabinet across different cold installations needs an
   explicit cabinet identity. No per-slot EEPROM copies.
3. A valid retained image takes precedence over a verified factory seed,
   then erased EEPROM if there is no required seed. Keep zero-initialized
   backup distinct from formatted retail memory. Refuse or detach a bad
   length without overwriting it. Follow the lineage handling in
   `top-session/src/saturn/saves.rs:76–159` for clock and backup.
   Seed once through the host boundary, record that seed and advance
   only from emulated time.
4. Drive pins at the current board tick, advance on busy expiry even
   without a poll and refresh PDR2 when DO changes. Keep the tentative
   AK programming edge and duration in a part profile. Test sequential
   wrap, enable/disable, abort, polling, reset and loss of power.
   Publish only completed cells on confirmed execution. Preserve pending
   writes in snapshots. Test foreign restore, retained rewind and
   speculative frames without dirtying the wrong lineage.

## 4. Scheduling, fields and state

### Time and order

Use `ClockRatio::new(578_196_864_000, 1)` on `ArcadeTimebase` with
`Time::arcade`. [ADR-0056 §2](../../adr/0056-saturn-family.md) gives
the NTSC revision-1 periods in ticks. Narrow and wide clocks take
21,515 and 20,191, one normal dot four clocks, one line 36,747,620,
68EC000 51,215, native sample 13,111,040, host sample 12,045,768,
SMPC 144,549 and calendar 17,645,168. This preserves the existing small
frequency adjustments. No disc ticks on the base board. Use checked
wide arithmetic, and add a board-specific admission bound to Arcade
as for CPS-3. Preserve the Saturn step margin before the horizon.

For each exclusive interval keep the external cut separately from the
earliest unserved device or processor position. Apply device deadlines
before a grant. Preserve Saturn tie revision 1 for common events
(raster, VDP1 step, sound CPU then sample, RTC then SMPC, timer, DSP,
line synchronization). Settle cabinet input, EEPROM and cart readiness
before a pin sample or access at the same tick. Record that additional
ordering as an ST-V choice. Respect locked TAS. Otherwise arbitrate SCU,
retained DMA, master DMAC/program then slave DMAC/program on ties.
Apply SMPC actions between steps. Change the clock origin only after
both live CPUs and devices can agree. Preserve the periods on each
side of the change and any outstanding bus occupancy.

`Devices::run_dma` currently charges the larger read/write cost
after a unit. Before adding variable waits, check service availability
for the whole request or save a resumable transaction with owner,
lane mask, grant, completed halves, buffered data and wake deadline.
Preflight indirect and unaligned reads as well. A denial must leave
the chip and address counters unchanged. Apply this to CPU, cache
fill, SH DMAC, SCU DMA and DSP paths. Never replace a stream read
with a backing-slice copy.

### VDP2 owns field pacing

`top-arcade/src/driver.rs:44–78` derives cuts from a constant ratio.
`top-session/src/arcade/mod.rs:159–194,225–231,267–281,308–352,427–463`
uses it for frame numbers, deadlines and advertised geometry.
`top-session/src/set_state.rs:63` consumes that number. The current
`Sink` and `set_output.rs:6–44` accept a flat picture, variable width
and samples. A width-only callback loses parity, blanking and raster
timing.

- Add machine queries for the next field cut and field ordinal, with
  the old formulas as defaults. Use VDP2's next two blank-in distances,
  current four-clock phase and origin. Pick the first prediction after
  the published cut and bound it by the longest field plus a line.
  Freeze that target for the interval as in Saturn. A mid-field mode
  change can invalidate alignment. Mark it, retain the real edge
  history and predict again from live state. Count actual blank rises
  independently of output, preserving the initial short interval,
  exclusive-edge convention and last completed ordinal across restore.
- Lend session storage during the pass and return a native field with
  source, aperture, parity, spans, period and completeness through
  [ADR-0063](../../adr/0063-video-frame-contract-views-interlace-rasters.md).
  Extract the reusable view from `top-session/src/saturn.rs:115–142,185–291`
  and parameterize its Saturn-only source check. Preserve mixed widths
  and 704 × 240 field capacity, 480 woven rows, before rotation. Update
  max dimensions, retained images and restore together. Drop incomplete
  output without stopping time. Keep presentation buffers out of state.
- As in `top-session/src/saturn/host.rs:115–138`, forward the emitted
  PCM position. The Saturn resampler drains indices from ceil(start /
  host period) up to but excluding ceil(end / host period). Arcade's
  default floor would duplicate or mislabel a partial period. Test cuts
  one tick either side of a sample and an exact split. Suppressing
  host sound cannot freeze the 68EC000, DSP or resampler history.

### Identity and restore

Extend `top-machine-arcade/src/state.rs:24–99,129–235,251–305,324–456,487–571`
and the existing `top-session/src/arcade/state.rs:1–14` path. Retain
the active-driver codec. Bind board and epoch, resource fingerprint,
clock and tie revisions, SH and sound CPU continuations, physical
population, area, panel, selected firmware, ordered slot identities,
assembled content and result-affecting execution settings. Distinguish
an absent slot from an erased installed board. Archive order, paths,
mutable cells and host presentation are outside immutable identity.

| Proposed path, trailing zeros omitted | State |
|---|---|
| 0 | Existing ARC0 header, board ID, published tick, DIP byte |
| 1 | Board timing, origins, grant, bus latches, pending transfers, field count, RAM and reset lines |
| 2.1, 2.2 | Master and slave SH7604, caches, peripherals and DMAC continuations |
| 3, 4 | SCU including DSP and DMA, SMPC including calendar and pin ownership |
| 5, 6 | VDP1 with both buffers, VDP2 with CRAM, VRAM and beam |
| 7, 7.1 | SCSP, RAM, DAC history, sound CPU continuation and receiver |
| 8, 8.1, 8.2 | Cabinet I/O and selection, EEPROM array and serial state, backup |
| 9.slot | Each populated cartridge's mutable device state, including partial uploads and output |
| 10.unit | Fitted auxiliary hardware only |

Use unique driver tags, preserve shared chip tags and append layouts
to `schemas/arcade.lock` and `schemas/shared.lock` as applicable.
Keep historical Saturn layouts and other boards readable. Bump affected
versions or epochs and update `top-systems/tests/standalone_ids/arcade.rs`
and Saturn witnesses if affected. Validate clocks, cut, pending access,
part configuration, buffer bounds, pin consistency and attachments
before mutation. Rebuild derived deadlines without reissuing a command.
Compare file, positional, rewind and hash paths at the same cut.

## 5. Milestones and acceptance

Each implementation PR starts with a cited module header, numbered
quirks, confidence, ledger links and project-authored failing tests.

- [ ] **M0 · Shared extraction.** Land the contract and dual-board
  witnesses in §2. Preserve retail state bytes, IRQ order, disc faults,
  controller reads and PCM. Run the same authored RAM program on both
  assemblies and prove there is no CD event on the base cabinet.
- [ ] **M1 · BIOS and service.** Register the diagnostic, IC8, explicit
  area, empty slot, minimal Test/Service contacts and serial pins.
  Check reset, held slave, clock changes, short first field, Test
  navigation and factory entry. Record empty-slot behaviour separately
  from the first populated memory test.
- [ ] **M2 · Plain cartridge.** Exercise packed and odd headers,
  cross-select reads, aliases and erased holes. Compare cache fills,
  direct/indirect DMA, DSP reads, contention, illegal routes and state
  cuts. Require firmware recognition and memory test before attract.
- [ ] **M3 · Playable cabinet.** Finish JAMMA outputs, X16 persistence,
  backup, RTC and PDR2 sound. Verify one credit, both starts, service,
  settings before/after Exit and cold restart, audio, rotated Shienryu
  and a complete play cycle. Record which storage changes.
- [ ] **M4 · 315-5881.** Implement the stream device separately from
  its ST-V adapter. Test source halves, restart, parameter changes,
  uncompressed and compressed line transitions, enable/readback,
  fixed-source DMA, competing reads and restore mid-line. Compare
  external protocol on two different populations. Require independent
  functional vectors before claiming transformed output.
- [ ] **M5 · 315-5838 and 317 variants.** Test each bank end,
  control reset, masked source writes, table upload lengths, dictionary
  order, prefix boundaries, raw/decoded selection and partial restore.
  Check both DecAthlete revisions and one Name Club service transaction.
  Qualify each 317 population independently. Reject unsupported
  variants explicitly.
- [ ] **M6 · Expansion.** Test six-button versus four-player harness,
  matrix, counter, ADC, trigger and hammer separately. Then qualify
  four fixed positions including holes, independent stream cursors,
  shared settings and selection while DMA is pending. Stage RAX,
  payout/link, capture/print and fishing CD/MPEG as separate devices
  with their own traces. Each remains unsupported until evidenced.

## 6. Verification and execution profiles

Compare step-by-step to a single uninterrupted Exact run with identical
inputs. Split just before, at and after grants, timer/blank coincidences,
a denied access, SK edges, busy expiry, slot changes and each stream
boundary. Record grant owner, tick, address, width, lanes, IRQ/vector,
field parity, pixel and PCM digests, state hash and changed durable
ranges. Repeat with inspection, video and audio disabled. Exercise
invalid states and horizon admission without partial effects.

Use Sega's service sequence and synthetic diagnostics as separate
checks. For local owner media pin image hashes, board revision,
cart population, area, harness, switch sequence, boot seed, reference
revision and options. Compare MAME for board wiring and Mednafen for
shared timing and AK pin traces within their documented limits.
Escalate conflicts to measurements. Never import reference source,
tables, media, keys, extracted assets or dumps. Record only hashes and
behaviour. Distinguish inventory, POST, attract, controls, sustained
play, correct output and speed in reports.

[Vision](../../VISION.md), [fast paths](../../process/FAST-PATHS.md)
and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md)
govern qualification. Offer **Exact** alone first. The kernel's
`Play` executor name is independent of the selected profile. Report
inherited limitations including U-4812 and unsupported mixer cases.
No title-specific waits, BIOS HLE, precomputed responses or altered
guest clocks. Any workaround needs a [hack record](../../process/HACKS.md).

Measure boot, idle, cart DMA, heavy drawing and sound separately.
Only then consider guarded immutable ROM spans, SH private execution
or parallel line work. Stop before a select/overlay boundary, grant,
watchpoint, write, IRQ, reset, output dependency or cut. Document the
exact model replaced and fall back before the first unsafe operation.
Provide an off switch and force every guard to fail in differential
tests. Play admits proved paths and explicitly accepted paths at a
named comparison granularity. Fast additionally admits disclosed
approximations. Bind result-changing profiles and inputs to identity,
require cold boot and separate incompatible state slots. Proved caches
are disposable. No speed estimate follows from console reuse.

## Measurement register

Only [the reserved Arcade range](../../unknowns/RANGES.md) is used.
Shared Saturn questions stay with the [existing study](../saturn/README.md).

- [U-6040 · Clock selection and area straps](../../unknowns/U-6040-stv-clock-area.md)
- [U-6041 · Boot, low RAM and backup aliases](../../unknowns/U-6041-stv-memory-aliases.md)
- [U-6042 · Sound memory and reset wiring](../../unknowns/U-6042-stv-sound-bus.md)
- [U-6043 · Settings, counters and game records](../../unknowns/U-6043-stv-retention.md)
- [U-6050 · Slot select and changeover](../../unknowns/U-6050-stv-slot-select.md)
- [U-6051 · Socket aliases and A-bus wait cycles](../../unknowns/U-6051-stv-socket-waits.md)
- [U-6052 · 315-5881 bus strobes and readiness](../../unknowns/U-6052-stv-5881-strobes.md)
- [U-6053 · 315-5838 and 317 bank selection](../../unknowns/U-6053-stv-5838-banks.md)
- [U-6060 · AK93C45F framing and programming](../../unknowns/U-6060-stv-ak93c45.md)
- [U-6061 · 315-5649 port decode and direction](../../unknowns/U-6061-stv-5649-ports.md)
- [U-6062 · Matrix, movement and trigger sampling](../../unknowns/U-6062-stv-panel-sampling.md)
- [U-6063 · Serial links and medal cabinet timing](../../unknowns/U-6063-stv-serial-payout.md)
- [U-6070 · Photo capture and print transport](../../unknowns/U-6070-stv-photo-transport.md)
- [U-6071 · Line, speaker and RAX audio routing](../../unknowns/U-6071-stv-audio-routing.md)
- [U-6072 · Sport Fishing 2 expansion path](../../unknowns/U-6072-stv-fishing-cd.md)

