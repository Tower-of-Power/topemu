<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sammy Atomiswave implementation plan

- 2026-12-29 · Arcade driver `atomiswave` · [hardware study](README.md)
- [U-5900..U-5939](../../unknowns/RANGES.md) · Proposal against
  [main at d79af118325487d6eec73b6ed0bfba3e159c77a5](https://github.com/Tower-of-Power/topemu/tree/d79af118325487d6eec73b6ed0bfba3e159c77a5).
  Paths and line numbers below refer to that revision under `crates/`.
- This plan allocates no board number, chip tag, source ID or dependency.
  All Atomiswave execution and performance claims remain **unverified**.

**Shortest route.** Keep the existing 16/8/2 MiB dimensions throughout
first boot. A paired synthetic RAM program can run as soon as the shared
board wiring and Arcade adapter exist. Firmware then needs the reset map,
boot flash, SRAM, RTC, video sense, minimal panel and an honest slot response.
A first digital game additionally needs the real cartridge interface,
verified protected reads, cabinet credit path and persistent state. None
of those stages needs larger NAOMI memory, JVS, a disc stack or link play.
[DC measurements](../dc/performance.md)
give a useful warning about speed. One DC match cost 27.9 CPU seconds per
emulated second on the measured host. Shared silicon shortens development
but gives no defensible date or real-time estimate.

## 1. Decisions and ownership

| # | Proposal | Reason |
|---|---|---|
| D1 | Append `BoardId::Atomiswave`, key `atomiswave`, in the existing Arcade family. | [ADR-0075 §§1–3](../../adr/0075-arcade-family.md) owns library, dispatch, time, identity and set lookup. |
| D2 | Share chip behaviour and one kernel-free assembly of the common parts. The machine joins board-specific endpoints. | [ADR-0060 §§1,4](../../adr/0060-dreamcast-family.md) and [DC D6–D13](../dc/plan.md#decisions) already separate processor, transport, renderer and sound. |
| D3 | Keep the 200 MHz comparison clock in `DomainId::Arcade`. | [Study §1](README.md#1-board-and-clocks). DC's domain, rate and scheduler identity belong to the console. |
| D4 | Run firmware from reset. Treat inventory, boot, playable controls and sustained speed as separate results. | POST, pending transfers, error screens and persistent settings are observable. |
| D5 | Describe the control kit, cartridge population and communication board independently. | A switch, a Maple function and a G2 register each have different timing. |

Follow [CONTRIBUTING](../../../CONTRIBUTING.md) and [clean-room policy](../../process/CLEAN-ROOM.md).
Before moving a contract shared by families, review one ADR with the DC
and NAOMI work. Each implementation starts with a source module header
covering the map, numbered behaviours, confidence, unknowns and pinned
file/line references. Keep comparison-only tests labelled `single-source`.

## 2. Reuse audit and extraction order

### 2.1. What is on main

The assembly exists today. The initial status in ADR-0060 predates it.
The table distinguishes reusable code from hardware assumptions that
currently live beside it.

| Source at the audited revision | Reuse | Required boundary or regression |
|---|---|---|
| [top-sh7750](../../../crates/top-sh7750/src/chip.rs) `chip.rs:5–49,90–149,304–386,530–597`, `cpu.rs:267–351` | `Sh7750::part`, exceptions, FPU, MMU, caches, store queues, DMA units, module clocks and horizon | Supply `External` for the board. Preserve `owed`, burst order and TAS exclusion. Pass mode pins and version explicitly. DC values in `top-machine-dc/src/machine.rs:31–35` are comparison inputs. |
| [top-dc map](../../../crates/top-dc/src/map.rs) `map.rs:8–132`, `board/access.rs:11–27,136–195,236–283` | Physical decode after translation, memory byte lanes, ordering, register side effects | Split out common targets. Select boot length, SRAM, cabinet and cart explicitly. Keep direct-path selector before folding. Audit ROM shutoff and G2 timeout rules by device. |
| [top-dc board](../../../crates/top-dc/src/board.rs) `board.rs:67–166,188–247`, `board/dma.rs:40–161` | Holly blocks, IRQ collection, channel 2, sort and Maple DMA, light-gun pulse | `Board::power_on` takes `GdRom`. `DriveUnit`, `drive_burst`, drive interrupts and console flash currently live beside the common parts. Remove these dependencies from shared wiring. |
| [top-holly](../../../crates/top-holly/src/bus_dma.rs) `bus_dma.rs:5–69,150–181,224–254,401–405`, `sb.rs:39–64,156–205`, `maple.rs:5–20,193–247` | `BusDma`, `Channel::Drive` as G1, protection, interrupt banks, host table walk, TA, YUV, SPG, VO | Keep channel encoding. Separate source readiness, transfer deadline and commit. Add missing cycle-register semantics once for both arcade boards. Check hard-coded graphics DMA ranges before widening. |
| [top-pvr2-format](../../../crates/top-pvr2-format/src/texture.rs) `texture.rs:71–77,139–151`, `top-holly/src/vram.rs:47–70` | Parameter and region formats, two 4 MiB banks, view conversion | No changes needed for AW capacity. A larger topology needs a value carrying bank size through both conversions. A longer slice alone still aliases. |
| [top-pvr2](../../../crates/top-pvr2/src/series.rs) `series.rs:41–111,158–195`, `scene.rs:128–134`, `frame.rs:140–147`, `readout.rs:75–81`, `params.rs:130` | Software tile jobs and ordered collection, readback and scanout | Share `top-dc/src/graphics.rs:30–91` register conversion, snapshot and line readout. Audit masks on every path including parameter pointers, texture fetch, destination and display for NAOMI. |
| [top-aica](../../../crates/top-aica/src/arm_bus.rs) `lib.rs:116–120`, `arm_bus.rs:15–35,66–80,103–123`, [top-arm](../../../crates/top-arm/src/arm7di.rs) `arm7di.rs:56` | AICA chip, RTC, DSP, ARMv3 `Arm60` with `arm7di::aica` | Keep two chips. `ArmTarget` folds to 2 MiB. Pass fitted size to ARM, SH-4, internal DMA, voice and DSP accesses together when adding 8 MiB. |
| [top-dc sound](../../../crates/top-dc/src/sound.rs) `sound.rs:13–51,56–110,173–238,268–347` | ARM reset/FIQ, memory arbitration, sample runner and overrun debt | Extract the pair with its bus and trace events. Pass external samples as values. AW supplies silence for absent CD-DA. Preserve the current sample boundary and outstanding timing questions. |
| [top-maple](../../../crates/top-maple/src/device.rs) `device.rs:74–96`, `controller.rs:6–36`, `top-machine-dc/src/maple.rs:17–142,237–245` | Frame codec, device contract, exchange phases and RAM transfers | Replace the retail responder and socket routing. The standard pad masks unsupported controls. AW needs C, Test and Service. NAOMI supplies its own bridge. |
| [top-machine-dc](../../../crates/top-machine-dc/src/console.rs) `console.rs:41–98,171–294,316–371`, `machine.rs:623–745`, `events.rs:21–116`, `schedule.rs:7–68` | Event settlement, part stepping, renderer join and next deadlines | Factor the common ordering out of disc reads, lid motion, VMU exchange and `DcTimebase`. The current G1 cost of 192 DC bus clocks per unit is drive-specific. |
| [DC output](../../../crates/top-machine-dc/src/output.rs) `output.rs:5–46,249–369`, `state.rs:66–144,354–472` | Beam state, field completion, resampling, restore invariants | Keep `DcHolly`, `DCST`, disc identity, VMU paths and DC codecs local. Provide Arcade field and save adapters. |
| [top-time](../../../crates/top-time/src/arcade.rs) `lib.rs:105–116,154,219`, `arcade.rs:7–50`, `dc.rs:23–33` | `ClockRatio`, `ArcadeTimebase`, `Time::arcade` | Use board-local integer deadlines and saved remainders. No cross-cabinet time comparisons. |

### 2.2. Dependency graph

Proposed names below are illustrative. Arrows mean permitted Cargo
dependencies. A family crate can represent shared hardware without a
separate selectable system. Both machine crates can consume it directly.

~~~text
top-runtime, top-session, top-content -> top-systems (assembly facade)
top-systems -> top-machine-arcade, top-machine-dc

top-machine-dc     -> top-core, top-dc, top-holly-board
top-machine-arcade -> top-core, top-arcade
                   -> top-holly-board and top-arcade-atomiswave (AW)
                   -> top-arcade-naomi (NAOMI)

top-holly-board (family) -> top-sh7750, top-holly, top-pvr2,
                            top-aica, top-arm, top-maple, top-audio
top-arcade-atomiswave (family) -> top-maple, top-eeprom-93c46 for SAMLAN
top-holly, top-pvr2 -> top-pvr2-format (library)
~~~

These are relevant edges only. Retain the existing permitted foundation
dependencies. The machine joins the common family and peripheral family
by supplying concrete adapters to the shared runner. Neither family
imports the other. No containment exception, machine-to-machine edge,
chip-to-chip edge or library that runs devices. Archive paths and host
clocks never enter this graph below the facade.

### 2.3. Shared prerequisites

1. **R0 — Freeze DC witnesses.** Capture project-owned tests for an SH-4
   delayed branch, a fault before MMIO, a TA burst, equal-depth pixels,
   ARM reset/FIQ, a Maple timeout and G1 underflow. Include a DC disc and
   VMU regression where owner media exists. Compare cuts, interrupts,
   memory, raw pixel codes, sound and existing state bytes before and after.
2. **R1 — Extract the common board.** Move graphics conversion and the
   AICA/ARM pair first, then shared Holly fields and RAM access. Lend main,
   texture and sound blocks independently of firmware media. Give the
   common runner immutable clock ratios and memory geometry. Keep current
   DC values as explicit defaults. Board-level code owns mutable boot
   devices and maps optional windows before common fallback.
3. **R2 — Separate endpoints.** The machine implements a small static
   adapter for boot and backup read/write/peek, G1 register and unit
   service, Maple request and line signals, G2 accesses, external audio
   and next event. Return pending, ready, end or error with a deadline.
   Commit advances the source exactly once after a successful unit.
   A readiness probe or debugger peek must never consume data. The
   current SH-4 `External` reads return synchronously. Reserve bus
   service before issue where possible. If decoding first reveals a
   wait, add a resumable request to the CPU continuation before any
   device effect. Save its address, width, direction, data and grant
   deadline. Test a cut during denial and exactly one effect on retry.
   Give DC its drive, generated Fujitsu settings flash
   (`top-dc/src/flash.rs:6–30`), discs,
   cable and sockets. Give AW IC23, SRAM, ROM board and cabinet. Leave
   console-specific paths in the DC wrapper. Keep kernel execution,
   workers, stop and save policy in each machine.
4. **R3 — Run two profiles through the same witnesses.** Preserve DC
   codecs by adapting fields in their existing order. Compare DC 16/8/2
   against AW 16/8/2 with equal clock inputs in a wiring test, then with
   their own rates. Require no media or endpoint events from another board.
   Keep the shared event loop free of per-title branches and per-chip
   dynamic dispatch.
5. **NAOMI handoff.** Land one geometry and G1 contract. AW can use the
   current small paths while NAOMI qualifies 32/16/8. Test the first byte
   above 16, 8 and 2 MiB, the last byte, both VRAM views and DMA/TA/DSP
   wrap separately. Check format address widths before broadening masks.
   Voice fetch and DSP ring accesses already consult backing length
   (`top-aica/src/play.rs:322–326`, `dsp.rs:380–399`). Fix ARM decode
   separately. Share raw Maple framing with the proposed NAOMI MIE
   endpoint. AW can answer standard requests synchronously through
   `Device`, with transport scheduling the reply. A programmable endpoint
   also needs a pending reply or silence. Keep NAOMI's decoder, cartridge
   protocols, DIMM, MIE/JVS, dual graphics and ELAN in its own assembly.
   It can consume the same chips without adopting the single-Holly runner.
   Coordinate on arcade field delivery and multiple saves.
   No dependency on NAOMI's release order.

## 3. Arcade integration

### 3.1. Sets and firmware

**Audit.** [top-arcade driver](../../../crates/top-arcade/src/driver.rs)
`driver.rs:9–42,82–154`, `romset.rs:17–96,117–145,299–332,346–497`,
[top-content](../../../crates/top-content/src/arcade/mod.rs)
`arcade/mod.rs:33,126–178,276–309,384–428,450–522` and
[top-runtime](../../../crates/top-runtime/src/family/arcade.rs)
`family/arcade.rs:141–211,335–405` already implement the set pipeline.

1. Add recipes in `top-arcade/src/romset/atomiswave.rs`. Register
   `GameDef` entries and auxiliary `RomSetDef` dependencies in
   `top-machine-arcade/src/drivers/mod.rs` with a driver in
   `drivers/atomiswave.rs`. Keep `awbios` auxiliary. Use a project-owned
   diagnostics recipe to exercise no-cart operation.
2. Start with **one** verified IC23 revision per recipe. Both IC23 loads
   in [M 841–850](README.md#9-references) target zero. The resolver
   replaces inherited slots but retains multiple local loads. Listing
   alternatives together would require both and overwrite one. Introduce
   explicit revision selection before adding alternatives, preserving
   `awbios` lookup and the chosen hash through `prepare`. The M macro groups
   words without an explicit reversal. Check a synthetic ascending pattern
   and reset fetch before choosing `Raw` or `Word16Swap`. Retain all IC48
   bytes in a separate region and test the four-slice visible mapping.
3. Reserve distinct `RegionId::Other` values for firmware, sparse cart
   and module images. Declare erase values per recipe, `bios_sets` for
   firmware and `device_sets` for kit dependencies. Use `parent` for
   compatible clone inheritance, e.g. `kofnwj` overriding `kofnw` program
   at zero. Use `archive_parent` for lookup alone where the entire layout
   changes, e.g. `rumblefp` versus `rumblef`. Preserve bad-dump flags.
   Do not treat a reference model's internal selector as a dumped key file:
   the key of the board logic is a cited value of the recipe.
4. Exercise named directories, ZIP and 7z, split, non-merged and merged
   parents with `arcade_set`. Resolve dependency order and replace complete
   load chains by region/base/lane. Check CRC32, SHA-1 and exact length,
   including renamed files. Do not select a game from a shared BIOS match.
   Search siblings and the firmware folder for auxiliary sets. Fail typed
   on a missing required socket. Leave optional and undumped holes erased.
5. Preserve descriptor and `rom.{i}` roles from `whole_set` through
   `Content` and reassemble with the selected layout. Check
   `LoadedRegions::assembled_from` and lengths before construction.
   Validate the 320 MiB sparse case against the host's 512 MiB input cap
   and measure peak allocation across audit and launch. Avoid retaining
   another full cart per rewind slot. Use the existing inventory-only
   refusal pattern for unimplemented devices. No CHD or disc dependency.

### 3.2. Cabinet and persistent media

**Audit.** `top-arcade/src/cabinet.rs:7–55,62–120` has four active-high
players and a switch byte. `nvram.rs:4–18` describes devices. The normal
session selects the first declaration (`top-session/src/arcade/mod.rs:49–59,
141–161,291–306`). The runtime's generic battery and EEPROM slots are 256
and 128 bytes and the ordinary boot path attaches one primary file
(`top-runtime/src/family/arcade.rs:40–65,426–480`). Reuse the multi-device
precedent in `family/arcade/cps3.rs`.

- Pack just SW-1 and SW-2 with `DipBank`. Start with SW-1 on (31 kHz, as
  on the NAOMI) and SW-2 off. Apply hardware polarity at the board edge. Map
  player bits 0–3 to FT0 bits 4–7, bits 4–8 to 2,1,0,10,9 and bit 10 to Start
  at 3. Leave the sixth action unconnected. Route Service1 and Test to
  13 and 14, coins to G2. Test every bit independently and in chords.
  Extend the typed panel input pattern in `top-machine-arcade/src/run.rs:220–246`
  for steering, pedals, relative movement, gun timing and calibration.
- Give SRAM an exact 131072-byte `BatterySram` declaration. Allocate a
  separate `Flash` save for mutable boot data, initialized from the
  selected firmware and bound to its digest. Preserve an explicit RTC
  seed and fractional phase. Add `Eeprom93c46` only with SAMLAN, using
  [top-eeprom-93c46](../../../crates/top-eeprom-93c46/src/lib.rs#L1-L23)
  after confirming pin order and organisation. Give
  a proven writable cart or Sega communications device its own geometry
  and identity. Never write into a source archive.
- Extend attachment, save enumeration, session synchronization and
  restore together under [ADR-0070](../../adr/0070-save-media.md). Use
  cabinet-scoped storage with an explicit cabinet identity for physical
  cart swaps. Default to an isolated cabinet per set. Keep cartridge
  changes keyed to media. Detach wrong-length or mismatched saves without
  overwriting them. Record committed changes only on retained execution.
  Test warm reset, power loss during programming, reload, rewind and
  speculative frames with independent dirty devices.

## 4. Scheduling, presentation and state

**Grid proposal.** Use `ClockRatio::new(529_200_000_000, 1)` on Arcade
tag 28. This is the alternative 200 MHz grid calculated in ADR-0060.
For the [nominal inputs](README.md#1-board-and-clocks) the intervals are
2,646/5,292/10,584 ticks per core/bus/module cycle, 19,600/39,200 per
full/half dot, 15,625 per audio reference clock, 12,000,000 per native
sample, 11,025,000 per 48 kHz sample and 264,600 per 2 Mbit/s Maple bit.
Use quotient and remainder for the RTC and non-integral intervals. Carry
ARM overrun across samples. Use checked wide intermediates and reject the
first unrepresentable target without partial mutation.

**Order proposal.** Preserve Arcade's exclusive cut. Run events strictly
before the target, retaining the next SH-4 part even if the cut is inside
one core period. Avoid DC's target rounding for arbitrary Arcade ticks.
At a tie settle SPG, render and TA, sound and ARM, cart or flash ready,
Maple, Holly DMA, on-chip clocks and DMA, then interrupt collection and
processor issue. Serialize bus ownership and unresolved wait states.
No DMA between TAS read and write. A fault precedes any endpoint mutation.
Compare against `top-machine-dc/src/lib.rs:34–50` and
`events.rs:21–116`. Its sample-granular ARM service, immediate render
writeback and incomplete DMA competition remain provisional. Revise
board timing and epoch together as measurements improve.

**Fields.** `top-arcade/src/driver.rs:44–78` computes fixed frame cuts,
`top-machine-arcade/src/drivers/mod.rs:107–123` supplies raster pixels
and optional variable width, and `top-session/src/arcade/mod.rs:309–352`
advances by that schedule. A programmable SPG can change totals during
the interval. Add a driver field deadline and completion counter with a
fixed-rate default for existing boards. Re-evaluate the deadline on mode
writes, and allow bounded progress while output is blank. Carry actual
aperture, dot periods, parity and dimensions through an Arcade field
adapter under [ADR-0063](../../adr/0063-video-frame-contract-views-interlace-rasters.md).
Rotate only at presentation. Compare native 44.1 kHz PCM and deterministic
48 kHz resampling independently. Persist filter history and use emitted
sample position for `PcmBatch.first` across cuts and restore
(`top-session/src/arcade/mod.rs:440–456`).

**Identity.** Extend the closed `ArcadeMachine` arms in
`top-machine-arcade/src/drivers/mod.rs:123–237`, construction in
`run.rs:34–176`, and `DriverConfig`, active scalar codec, block enumeration
and validation in `state.rs:24–99,181–298,305–499`. Keep the existing
single board master and choose the driver once per interval.

| Proposed path, trailing zeros omitted | Contents |
|---|---|
| 0 | Existing ARCD machine, ARC0 board ID, tick and DIP header |
| 1 | AW schedule, tie revision, memory ownership, main RAM, switch and output latches |
| 2 | SH-4 continuation, delay slot, MMU, timers, DMA, pending exception |
| 3 | Holly, VRAM, TA partial parameter, render deadline, SPG/beam, pending field |
| 4 and 4.1 | AICA, RAM, RTC, mixer and ARM continuation with clock debt |
| 5 | Cartridge selectors, bank, partial transfer, ready edge and optional mutable sectors |
| 6 | Boot flash commands, busy deadline, mutable storage and motherboard SRAM |
| 7.port | Active Maple devices, exchange phase, gun or axis state |
| 8 and 9 | Populated communication module and resampler respectively |

Assign unique board tags at implementation. Append layouts to
`schemas/arcade.lock`, shared layouts to `schemas/shared.lock`, and extend
`top-systems/tests/standalone_ids/arcade.rs`. Preserve existing DC and
Arcade witnesses. Bind board epoch, both CPU continuation revisions,
resource table, clock/tie revisions, immutable assembled digest, firmware
revision, board population, switch selection, initial clock policy and
execution profile. The existing two continuation slots need review before
adding an auxiliary CPU. Mutable saves belong in state. Validate all
attachments, indices, geometry and deadlines before changing live state.
Reject a different kit even when the game bytes match.

## 5. Milestones and acceptance

~~~text
R0 -> R1 -> R2 -> R3
R3 + set resolver + firmware + SPG/audio adapters -> M0a
M0a + diagnostic cartridge -> M1 -> M2
M0a + minimal panel (+ M2 if firmware requires a cart) -> M0b
M0b + M2 + digital cabinet + multiple saves -> M3 -> M3b
M3 -> M4 controls and M4b communications independently
M3 + each available cabinet configuration -> M5 verification
R1 -> NAOMI larger memory tests independently
~~~

Each row is a reviewable exit criterion. Bring up basic audio and video
at M0 and repeat the detailed checks throughout. A blocked optional
module does not prevent verification of a digital cabinet.

| Done | Stage | Work and evidence required to exit |
|---|---|---|
| [ ] | R0–R3 | DC witnesses unchanged. Same diagnostic on both small geometries. Verify 0D alias, narrow/wide pixel readback, ARM FIQ and independent endpoints. |
| [x] | M0a reset | Select IC23 by hash. Boot a synthetic reset program, verify all block boundaries, timers and IRQ masks, then run owner firmware unmodified. Record the first slot probe and no-cart result. Result: [U-5904](../../unknowns/U-5904-atomiswave-post.md). |
| [ ] | M0b service | With the required medium present, reach the real menu by Test and SW-2. Navigate with Service and both Start durations, run RAM and colour tests, record SPG, RTC and first audio. Keep this gate open if the BIOS requires M2 first: it does, `awbios` holds no menu (U-5904). |
| [x] | M1 first cart | A project-authored diagnostic loader and synthetic device exercise PIO, records, file offsets, banks, DMA into RAM and an SH-4 handoff. Verify failure on truncation, abort and denied destination. This proves transport only. Result: `crates/top-machine-arcade/src/tests/atomiswave/cart.rs` runs a Type 1 cartridge with the `dolphin` layout behind the board logic of a made-up key to the handoff. It also covers reset and a savestate inside a DMA, and the Type 2 banks. |
| [ ] | M2 protected media | Restore DMA words with the board logic that the recipe's key selects, and leave PIO words as they are. Check the program checksum once at load, and refuse a mismatch with its reason. By the owner's decision of 2026-12-31 the source holds the tables and keys as cited facts ([§4](README.md#boot-and-protection-boundary)). No key search, default key, patched code or substituted result. Result so far: `protection.rs` and 34 recipes, tested with made-up images. Open: firmware-led header, program transfer and normal handoff with an original Type 1 set. |
| [ ] | M3 digital play | Start with `dolphin` for one Type 1 program and five data sockets, then `ggx15` for credit polling and `kofnw` / `kofnwj` for clone handling. Require attract, both coin slots, Start, a repeatable playable interval, service return and a cold boot retaining settings. Verify all five actions on the I/O screen. Result so far: a set starts from the headless tool and the desktop library, with both switches in the game's settings, two players, both coin slots, Service and Test, savestates and a file for the battery SRAM. Tested with project-owned programs only. Everything that needs an original set is open. |
| [ ] | M3b coverage | `ngbc` / `ngbcj` and `mslug6` for Type 2, `blokpong` for Type 3 and rotation, `rumblefp` for a replacement development layout. Check first/last populated data and absent banks. Qualify IC48 independently. |
| [ ] | M4 controls | `ggisuka` four players and four chutes, `maxspeed` / `ftspeed` pedal and steering sweeps, `sprtshot` gun pulse and offscreen, `basschal` relative counts. Compare both ID readback and guest reports. |
| [ ] | M4b communications | Separate serial, SAMLAN and Sega-board fixtures. Replay deterministic local links, unplug and reconnect across a cut. Verify `xtrmhnt2` missing board versus present offline before reporting support. |
| [ ] | M5 A/V and reproducibility | Compare both monitor modes and field parity, crosshatch edges, TA list and render IRQs, render-to-texture bytes, mono and isolated L/R/C tests and one second of native/host PCM. Match uninterrupted execution after restore and publish measured performance separately. |

Set evidence and cabinet qualifications are in [§§4–7 and M 1519–1557](README.md#9-references).
The order above is a proposed test sequence. No title is a correctness
switch. M0b can depend on M2, so the no-cart result is a separate gate.

## 6. Verification and execution profiles

- **CI without media.** Use project-authored SH-4/ARM programs and small
  patterned sockets. Check both half-write orders, repeat PIO reads,
  31/32/33-byte tails, crossing an allowed DMA limit, end of bank,
  enable cancellation, IRQ acknowledge, simultaneous coin and Maple
  activity, and saves one tick before, on and after each transition.
  Assert state, memory hashes, edge trace, picture and PCM after replay.
  Add corrupt state and wrong-kit cases that leave the prior run intact.
- **Owner and hardware runs.** Record revision, hashes, panel, DIP state,
  clock seed, input edges, profile, cut sequence and first divergence.
  Compare operator-visible outcomes against S, bus events against the
  named provisional source, and pixels against the shared software model.
  Report skipped media cases explicitly. Keep media, captures containing
  game data and extracted assets outside issues, commits and PRs.
- **Inspection.** Provide side-effect-free views of SH-4 PC, pending
  transfer and IRQs, Maple phase, cabinet edges, SPG line, audio position
  and flash busy status through `top-host-api/src/debug/family/arcade.rs`.
  Coordinate the Arcade extension registration if still absent. Keep
  board commands off the common probe. Add product text to `arcade.ftl`.
- **Exact first.** [VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md)
  and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md)
  govern qualification. Offer Exact alone initially. No BIOS HLE, first-read
  coin injection, fabricated network readiness or title-specific waits.
  Any workaround requires a [hack record](../../process/HACKS.md).
- **Qualification.** Measure reset, menu, loading, first play and heavy
  effects separately. Candidate optimizations are SH-4 block reuse with
  translation and code-write invalidation, G1 batching bounded by the
  earliest observable read, competing bus event, IRQ or cut, and parallel
  tiles with deterministic collection. Document the replaced model and
  guard, provide an off switch and fall back before the first unsafe
  operation. Compare fixed synthetic input sequences,
  including forced guard failure, against Exact at every event boundary.
  Never reduce guest clocks. Play admits proved paths or accepted ones by
  recorded decision. Fast additionally admits disclosed approximations.
  Bind result-affecting profiles and inputs to identity, require a cold
  boot for incompatible profiles and keep proved caches out of state.
