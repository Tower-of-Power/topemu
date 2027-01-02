<!-- SPDX-License-Identifier: MPL-2.0 -->
# PlayStation-based arcade boards · implementation plan

- 2026-12-29 · [Hardware study](README.md) · [U-5980..U-6039](../../unknowns/RANGES.md)
- Audit of [main at 58cea1b34a1d53a348964d8fa8c8876b0672defc](https://github.com/Tower-of-Power/topemu/tree/58cea1b34a1d53a348964d8fa8c8876b0672defc).
  Source paths and line numbers below start under `crates/` at that revision.
- Proposal only. No driver IDs, state tags or dependencies allocated.
  All arcade compatibility and throughput remain **unverified**.

**First boot and first play are different targets.** Start with a synthetic
program running on both machines. System 11 has no disc controller to
bring up and exercises a wide boot window immediately. The original Tekken
board also needs early graphics, a C76 for controls and a C352 for audio.
A one-bank Capcom ZN-1 is the best candidate for early *play* if matching
device inputs and serial support are available. Its extra audio processors
already run in CPS-2. The [input MCU](README.md#motherboard) firmware
is undumped in Z 3383–3384. Test the serial interface independently
and keep play unverified until the real input path is qualified. GV
fits the retail memory sizes but needs a SCSI bus before
the first game read. See [board comparison](README.md#1-board-and-clock-comparison).

## 1. Decisions and ownership

| Decision | Consequence |
|---|---|
| Follow [ADR-0075 §§1–3](../../adr/0075-arcade-family.md) | Keep `Family::Arcade`, `System::Arcade`, `ARC`, `arcade`, and the `top_systems::arcade` facade. Library entries select a set and a stable driver. |
| Separate timing and wiring from set inventory | Proposed keys `namco11`, `zn1_capcom`, `zn2_capcom`, `fx1a`, `fx1b`, `konami_gv`, `namco12`, `konami573`. Append a unique `BoardId` and epoch per driver. Give other ZN overlays their own keys when qualified. Clones reuse the driver. |
| Build a fixed population at launch | Validate CPU and video revisions, oscillator ratios, RAM, boot span, slot and lane map, audio board, cabinet, protection devices, optional media and initial DIP banks together. Reject impossible combinations. Never infer them from a title, BIOS alone or padded ROM length. |
| Keep the console contract | [ADR-0053](../../adr/0053-playstation-family.md) governs the retail wrapper. Preserve its clocks, ordering, cards, CD and saves. Changes to shared interfaces need an ADR and witnesses for both consumers. |
| Implement at the owning layer | Follow [contribution rules](../../../CONTRIBUTING.md) and [clean-room policy](../../process/CLEAN-ROOM.md). Each device and board gets a `//!` specification with map, numbered behaviours, confidence, ledger IDs and pinned file/line citations before implementation. |

### Proposed dependencies

```text
top-content, top-runtime, top-session -> top-systems
top-systems -> top-machine-psx, top-machine-arcade

top-machine-psx    -> top-core, top-psx, top-psx-cdc
top-machine-arcade -> top-core, top-arcade, top-psx, top-arcade-psx

top-psx (family) -> top-r3000, top-gte, top-mdec, top-psx-gpu, top-psx-spu
top-arcade-psx (proposed family) -> top-z80, top-dsp16, top-qsound,
                                   top-eeprom-93c46, board-specific chips
```

Relevant edges only. Keep existing permitted foundations. Today
[top-psx](../../../crates/top-psx/src/lib.rs) (`lib.rs:12–34,61–90`,
`Cargo.toml`) is a kernel-free family with only `top-state`. Extend its
architecture declaration as the common wiring moves into it. Keep each
chip independently testable. Put pure formats in libraries. The proposed
`top-arcade-psx` owns expansion decoders, local processors, sound
subassemblies and cabinet pin state. `top-arcade` owns declarations and
region assembly. Neither family imports another family.

Define a small endpoint trait in `top-psx`. A concrete adapter local to
each machine implements it over that machine's devices. Pass values and
borrowed buffers for bus requests, grants, pin transitions, beam events,
sample pairs and deadlines. Keep scheduler, workers, trace publication,
host media requests and state adapters in the machines. No dependency
between machines or between chips. Add each driver under
`top-machine-arcade/src/drivers/` and register it in `drivers/mod.rs`.
Match the closed enum once per interval, then use static dispatch inside.

## 2. Shared hardware audit

The board, the DMA service and the display position moved from
`top-machine-psx` to `top-psx` on 2027-01-01 (ADR-0053). The line numbers
below for `board.rs`, `transfer.rs`, `beam.rs` and `output.rs` are those
of `22f5e78e61`, before the move.

### 2.1. Processor and motherboard

| Main source | Reuse | Change or test before Arcade |
|---|---|---|
| [top-r3000](../../../crates/top-r3000/src/lib.rs) `lib.rs:69–145,182–204`, `cpu.rs:56–127,224–301` | Interpreter, cache, delays, exceptions, bus faults, partial stores and coprocessor interface | `CLOCK_HZ` describes retail. Pass the board's clock conversion outside the instruction engine. Preserve cache refill waits, load delay and fault ordering on a bank change. Bus calls currently return synchronously. |
| [top-gte](../../../crates/top-gte/src/lib.rs) `lib.rs:77–167,204–217`, [PSX machine](../../../crates/top-machine-psx/src/machine.rs) `machine.rs:64–100,273–334` | COP2 adapter, flags, stalls, IRQ sampling before instruction and post-step settlement | Extract the adapter. Keep busy deadlines in the proper clock domain. Test a dependent read across an IRQ and cut. |
| [top-mdec](../../../crates/top-mdec/src/lib.rs) `lib.rs:105–149,182–199` | Decoder, 32-word FIFOs and DMA0/1 demand independent of media | Feed from RAM on a ROM-only rig. Check both starvation directions, output packing and reset mid-block. Retain the provisional 512 system clocks per block (U-4560) pending measurements. |
| [top-psx map](../../../crates/top-psx/src/map.rs) `map.rs:85–122,159–194,224–258`, `memctl.rs:178–261,298–366,441–486` | Segment translation, scratchpad exclusions, delay registers, window and bank checks | Retail decode folds the first 8 MiB to 2 MiB and admits 512 KiB of firmware. Select enabled banks before folding. Carry 2/4/16 MiB fitted RAM and up to 4 MiB program span through fetch, data, DMA, debugger and restore. Test the upper half of COH-716 separately. |
| `top-psx/src/expansion.rs:80–106`, [retail board](../../../crates/top-psx/src/board.rs) `board.rs:98–134,241–268,719–752,805–813,890–978,989–1055` | Empty and power-of-two ROM endpoints are useful controls | Retail selects empty expansion, ignores expansion writes and reads ones on Expansion 3. Fetch admits RAM, firmware and Expansion 1. Decode board-specific directions, executable windows, widths, lanes, waits and holes before fallback. Preserve separate non-consuming peeks. |
| `top-psx/src/irq.rs:56–85,133–168`, `timers.rs:119–194,275–315` | Latching, mask, counter modes and beam inputs | Route external IRQ10 to the existing lightpen bit without renumbering. Test interrupt clear with the peripheral still asserted. Feed system, dot and blank clocks separately. |
| `top-psx/src/sio0.rs:375–438`, `sio1.rs:331–430,570–696` | Serial registers, shift timing and SIO1 pins | Expose SIO0 clock, select, data and DSR edges beneath the byte responder for ZN. Keep retail pad/card sockets local. JVS and cassette latches need their own wiring. |
| [top-psx-cdc](../../../crates/top-psx-cdc/src/lib.rs) `lib.rs:33–101,153–204,312–323` | Retain console commands, media licensing, CD-DA and XA in the retail endpoint | Remove unconditional stepping and DMA3/IRQ2 production from common wiring. GV and 573 have separate transports. Absence of the controller must survive reset and restore. |

### 2.2. Video, audio and DMA

**Graphics.** [top-psx-gpu](../../../crates/top-psx-gpu/src/gpu.rs)
`gpu.rs:18–31,141–159,339–346,494–504,624–646` has Early (v0) and
Later (v2) selection and a GP1(09) `large_memory` control. GP-11
needs a third revision. `vram.rs:8–65,105–109,140–169`, `setup.rs:56–57,301`,
`display.rs:39` and `lib.rs:176–208,217–249` impose 512 rows, nine-bit
coordinates or retail suppression of absent texture data. Separate
physical rows, revision-specific command fields and high-page enable.
Trace Y through clipping, raster writes, mask tests, texture and CLUT
fetches, cache tags, fills, copies, CPU transfers, scanout and codecs.
Use different sentinel colours at rows 0, 511, 512 and 1023. Cross row
511 in both directions. Exercise GP1 reset, GP1(09) and the v1 GP1(20)
case independently. Qualify v2b timing separately (U-5980..U-5982).

**Sound.** [top-psx-spu](../../../crates/top-psx-spu/src/lib.rs)
`lib.rs:72–157,197–207` supplies 24 voices, capture, reverb and
`0x40000` halfwords. Retain it and DMA4 where fitted. In
`top-psx/src/board.rs:526–660,675–695` sample production
follows 768 system clocks alongside timers, beam, disc, sockets, GPU
and MDEC. Give the SPU its own 33.8688 MHz input. Check 44,100 pairs
per second on both Capcom clocks. Leave the Namco Sony sound path
unpopulated in the comparison pending U-5990.

**DMA.** [top-psx](../../../crates/top-psx/src/dma.rs)
`dma.rs:131–181,347–404,491–590` has 24-bit base addresses and a
provisional expansion cost of 20 clocks per word.
`top-psx/src/transfer.rs:141–200,216–249,265–301` leaves
expansion demand false, discards or zero-fills transfers and uses retail
RAM decode. Keep priority, chopping, GPU FIFO pacing, linked lists and
ordering-table clear. Test DMA6 and list termination at the top bank
before widening any mask. Add a DMA5 endpoint with distinct request,
grant, data, terminal count, abort and IRQ events. Save source selection,
address, direction, outstanding grant, partial word, remaining count
and deadline. A withdrawn GV request may strand one to three bytes.
A 573 transfer may stop between two host-issued IDE reads. A System 12
ROM source can change independently of the visible PIO page.

### 2.3. Auxiliary silicon

| Source | What transfers | What remains |
|---|---|---|
| [top-z80](../../../crates/top-z80/src/state.rs) `state.rs:160–199,395–468`, `engine.rs:1562–1586` | CPU, bus cycles, INT and NMI edge tracking | Supply ZN or FX maps and clock rates. Save the pending latch and edge identity. A held line must not retrigger on restore. |
| [top-qsound](../../../crates/top-qsound/src/lib.rs) `lib.rs:6–45,142–241`, [top-dsp16](../../../crates/top-dsp16/src/lib.rs) `lib.rs:150–182,313–350,399–420`, `pipeline.rs:227` | DL-1425 ports, sample pins, serial pairs and executing DSP16A | Validate device image layout, reset and bus delays. Propagate DSP faults. Check first ready transition and pair placement before any host resampling. |
| [CPS-2 audio](../../../crates/top-arcade-cps2/src/audio.rs) `audio.rs:5–28,42–123`, `lib.rs:88–97`, `media.rs:11–16,66–108` | Existing board demonstrates the 8 MHz Z80, 60 MHz input, DSP cycle every two clocks, sample capture and ready after cycle | Preserve pin ordering in a shared subassembly assembled by both machine adapters if identical. CPS-2 expects a `0x6000`-byte device image with 4096 initial LE words. Verify ZN packing independently. CPS-2 banks from `10000` with shared RAM at `C000`. ZN banks from `8000` with a port-zero NMI acknowledge. Test INT separately (U-6002). |
| [93C46](../../../crates/top-eeprom-93c46/src/lib.rs) `lib.rs:29–46,70–101,188–260` | GV ×16 serial organisation, output drive and busy timing | Verify seed byte order, write enable and busy across chip select. AT28C16 needs parallel writes and completion timing. FX FRAM and 573 timekeeper need distinct models. |
| [top-opnb](../../../crates/top-opnb/src/lib.rs) `lib.rs:212–226`, [top-m68000](../../../crates/top-m68000/src/lib.rs) | Four-channel FM variant for comparison, 68000 core for Raizing and Atlus | Resolve six-channel B population before claiming FX-1A fidelity. Implement TC0140SYT. FX-1B requires MN1020012A, ZSG-2 and TMS57002. Qualify YMZ280B and YMF271 independently. |
| [SCSI](../../../crates/top-scsi/src/lib.rs) `lib.rs:2–24`, [CD target](../../../crates/top-scsi-cdrom/src/lib.rs) `lib.rs:5–50`, `profile.rs:12–81` | Protocol values and timed CD target with inquiry, sense and vendor choices | Build NCR53CF96 initiator and qualify Toshiba command set, asynchronous phases and no-disconnect assumption. Reassess command overlap for ATAPI before sharing target logic. |
| [top-optical](../../../crates/top-optical/src/lib.rs) `lib.rs:2–38`, [ADR-0090](../../adr/0090-shared-optical-drive-part.md) | Pickup motion, lid, spin, sector phase and raw frame with Q | Compose beside the controller. Give each mechanical event one owner. The SCSI target already interpolates seeks and schedules sectors. Separate those timers before delegating motion and compare both timelines. Keep command latency, FIFO, DMA and IRQ in the transport. |
| [top-m48t08](../../../crates/top-m48t08/src/lib.rs) `lib.rs:12–80` | Candidate 8 KiB timekeeper core with BCD counters, read freeze, write staging and deterministic seconds | Qualify M48T58 century and battery bits (K 573–607), calibration, stop and write protection on a separate variant. Preserve the CD-i model. |
| [CPS-3 flash](../../../crates/top-arcade-cps3/src/flash.rs) `flash.rs:2–31,38–45,86–124,209–289` | Candidate MBM29F016A behaviour (U-5683) | Extract a chip only after command, ID, erase geometry and polling match. Leave CPS-3 SIMMs local. Test GV ports and 573 paired lanes, card geometry and write protection separately. |
| [MPEG audio](../../../crates/top-mpeg1-audio/src/layer3.rs) `layer3.rs:2–29` | Deterministic Layer III MPEG-1/2 push and step decoder, saveable state | Model MAS3507D bus, buffering, demand, reset, frame sync and DAC timing around it. Test reservoir continuity and underrun with original synthetic data. |

## 3. Extraction and scheduling prerequisites

1. **Freeze retail witnesses.** Capture reset and first cached fetch,
   branch/load delay, COP2 dependency, timer IRQ, DMA list ending before
   the last draw, CD read, card transaction, interlace, SPU and a save
   across each. Preserve the existing
   [drawing-list regression](../psx/plan.md#51-firmware-drawing-list-v11-4301).
   Compare ordered events, RAM, pixels, native PCM and state bytes.
2. **Move common wiring in small steps.** Extract address selection and
   geometry, then CPU/GTE and device settlement, then DMA and beam.
   Pass an explicit retail profile at each step. Let the endpoints own
   reset mapping, expansion, serial attachments, removable media,
   external interrupts and sound feeds. Prove an empty Arcade endpoint
   never clocks a retail drive or returns a controller ID.
   Two parts of this step wait. No Capcom ZN board uses DMA5, so its
   endpoint comes with the first board that does, on the event-driven
   loop. The 1024-row video memory of the COH-1002C and later boards
   comes after the GPU speed work, as one change. Until then ZN-1 targets
   the COH-1000C games.
3. **Make pending work representable.** The retail runner can exceed
   its requested clocks, yielding between instructions or every 512
   clocks during stops. Most DMA effects occur up front
   (`top-machine-psx/src/lib.rs:22–84`, U-4587).
   `top-machine-arcade/src/run.rs:2–24,34–185` requires an exclusive
   target with one board master. A processor step followed by subtracting
   overshoot cannot undo a mailbox read. Split issue, wait and retirement
   before exposing an effect. For synchronous CPU calls add a resumable
   continuation at bus boundaries, including fetch/refill and faults.
   Save the operation, lane data, remaining cycles, bus owner and read
   result if sampled. Resume without issuing an acknowledged access again.
   Preserve the old retail settlement contract behind its adapter.
4. **Order simultaneous events.** Keep one deterministic board event
   loop. Advance to the earliest device deadline, external input or cut.
   At the cut leave coincident edges pending. Within a tick apply due
   pin changes, settle device outputs and bus grants, commit transfers
   once, latch interrupts and sample the next CPU boundary. This is a
   testable ordering choice. Spell out ties per device, including DSP
   ready versus a new command, H8 versus main RAM writes, and IRQ10
   versus controller status reads. Log the first disputed edge against
   the corresponding [open question](README.md#8-known-unknowns).
5. **Run paired probes.** At equal inputs compare the retail profile and
   a synthetic Arcade rig with 2/1 MiB and SPU. Vary one dimension at
   a time. Add a 4 MiB reset region with different values at each
   512 KiB boundary. Test fetch, byte, halfword, word, partial store,
   DMA and peek at each boundary, unmapped lane and alias. Check the
   running image again after reset and restore.

### 3.1. Time, fields and sound

Use `DomainId::Arcade` (28), never `Psx` (20), even at equal rates.
See [top-time](../../../crates/top-time/src/arcade.rs)
`lib.rs:99,116,154,219`, `arcade.rs:7–50`, `psx.rs:23–101`.
Propose `ClockRatio::new(529_200_000_000, 1)` for the NTSC comparison,
using the retail rational rather than rounded MHz. Each interval below
is in Arcade ticks. The table converts the proposed rates into periods.

| Source | Ticks per edge or pair |
|---|---:|
| System 33.8688 MHz / provisional 50 MHz | 15,625 / 10,584 |
| Video / nominal 3412.5-clock line | 9,856 / 33,633,600 |
| Z80 8 MHz / DSP16A 30 MHz | 66,150 / 17,640 |
| 44.1 kHz source / 48 kHz host | 12,000,000 / 11,025,000 |

Use checked wide products, a horizon allowing the longest pending event
and saved fractional phase for non-integral periods such as 32,768 Hz.
Never round each individual interval. Keep beam, drawing and processor
clocks separate when moving to CXD8661R. A clock correction changes the
affected board's epoch. Times on different cabinets remain incomparable.

[top-arcade](../../../crates/top-arcade/src/driver.rs) `driver.rs:9–78`
computes frames from a fixed refresh ratio. The machine sink in
`top-machine-arcade/src/drivers/mod.rs:107–189,237` and
[Arcade session](../../../crates/top-session/src/arcade/mod.rs)
`mod.rs:161–180,309–364,426–461` assume a fixed picture, next frame
and advertised rate. The session takes the clock numerator and computes
the first audio index from a cut with board-specific rounding.

- Preserve this path for existing drivers. Add a field-driven option
  shared with other raster boards. Use the actual beam transition from
  `top-psx/src/beam.rs:44–128,193–245,266–327` and field
  assembly in `output.rs:28–80,98–165,180–226`. Run to one completed
  field or an earlier stop. Save partial lines and parity. Never predict
  the next field from an initial refresh after a mode write.
- Follow [ADR-0063](../../adr/0063-video-frame-contract-views-interlace-rasters.md).
  Carry blanking, line widths, visible rectangle, aspect and field kind
  to the sink. Rotate at presentation and invert that transform for
  pointing. Test 263/262 alternation, progressive, 15/31 kHz kits,
  blank display and a reset halfway through a field. A hidden frame
  still clocks the guest.
- Emit each native source at its own edges. Preserve SPU resampler
  history, QSound DAC holds, C352 routing, drive audio, amplifier and
  mute switches before host mixing. Save the next 48 kHz index for
  `PcmBatch.first`. An edge exactly at the exclusive cut belongs to
  the next interval. Compare one long run against arbitrary partitions,
  including suppressed output. Never make a field consume a fixed pair count.

## 4. Arcade integration

### 4.1. Inventory, disks and cabinet

[Registry](../../../crates/top-arcade/src/driver.rs) `driver.rs:82–154`
and [regions](../../../crates/top-arcade/src/romset.rs)
`romset.rs:17–126,260–285,299–332,346–497` provide signatures,
dependencies, lane loads, typed and other roles, and `ChdEntry`.

1. Declare game-specific signatures, parents, BIOS, device, country,
   program, data, audio, sample and factory regions separately. Check
   original length, CRC32 and SHA-1 before lane assembly. Test merged,
   split and non-merged sets with the same assembled digest, inherited
   lane replacement including continuations, renamed members, missing
   required parts and optional erased holes. Avoid matching a whole
   family from shared firmware. Distinguish inventory from a runnable
   configuration when an essential device is undumped or unsupported.
2. `top-content/src/arcade/mod.rs:81–88,450–550` resolves CHDs by
   header SHA-1 and collects paths, skipping absent optional entries.
   `top-runtime/src/family/arcade.rs:141–211,335–405` currently passes
   the descriptor and `rom.{i}` parts onward, losing the disks.
   Carry declaration indices and stable install/play roles through
   selection, content identity and preparation. An absent optional
   disk must not shift later slots. Keep ADR-0075 search order. Header
   recognition leaves hunk integrity to the reader.
3. Reuse the host [CD reader](../../../crates/top-content/src/disc/chd.rs)
   `chd.rs:7–66,176–198,344–435` for read-only tracks. Qualify data,
   pregaps, audio, seek errors and truncated hunks. Expose `MediaControl`
   only on equipped sessions (currently absent at `mod.rs:361–364`).
   Model tray changes and sense through the controller. Rebind the
   correct logical disk and pending sector after restore. A host miss
   pauses delivery without advancing emulated time. No paths or host
   timing in device state.
4. `top-arcade/src/cabinet.rs:7–56`, `top-session/src/arcade/devices.rs:1–60`
   and `top-machine-arcade/src/run.rs:220–254` cover active-high logical
   panels with four players and six actions. Convert polarity and harness
   mapping only at the board. Add typed axes, relative counters, pointers,
   pedals, lamps, meters, lockouts and feedback where fitted. Preserve
   short coin pulses and independent service/test. Session caps currently
   disable timestamped input (`mod.rs:65–75`). Qualify ordered input
   edges, ADC sampling, offscreen and calibration before advertising
   guns or rhythm controls. Replay local links from deterministic inputs.

### 4.2. Persistence and restore

`top-arcade/src/nvram.rs:4–18` lacks a parallel EEPROM kind.
`top-session/src/arcade/mod.rs:49–59,141–161,282–307` and
`top-runtime/src/family/arcade.rs:40–65,426–480` handle a first save
plus exceptions for extra storage. `family/arcade/cps3.rs:25–104`
provides a multi-device precedent.

- Generalize to a validated list of stable device keys, kinds, lengths,
  erased values and optional factory sources under
  [ADR-0070](../../adr/0070-save-media.md). Examples are ZN parallel
  EEPROM with FX FRAM, GV serial EEPROM with daughtercard flash, and
  573 internal flash, both cards, timekeeper and mutable cassette stores.
  Keep ordinary work and mailbox RAM volatile unless backed by evidence.
- Seed only a new device. Bind slots to set, cabinet and removable device
  identity. Keep writable bytes separate from immutable content. Reject
  bad sizes, duplicate keys and mismatched media before mutating live
  state. Retain write/erase progress, RTC seed and divider, serial shifts
  and dirty generations. Commit only retained changes. Test speculation,
  rewind, restore lineage, interrupted install and cold power cycles.
- `top-machine-arcade/src/state.rs:24–99,191–298,305–499` currently
  has two continuation identity slots. Extend the driver-specific
  identity for every active processor. Include clock ratios, population,
  DIP banks, resource table, epoch, assembled digest, disk/device identities
  and result-affecting execution choices. Preserve `ARCD` and `ARC0` at
  path `[0,0,0,0]`, driver at `[1,0,0,0]` and chip instances above it.
  Save only active devices. Validate pending deadlines and cross-device
  ownership before publishing a restore.
- Keep retail `PSX1`, disc/card bindings and codecs local
  (`top-machine-psx/src/state.rs:62–147,212–300,442–585`, `state_tests.rs`).
  Append new layouts and versions in `schemas/arcade.lock` and shared
  chip layouts in `schemas/shared.lock`. Preserve existing witnesses,
  bump affected versions or epochs and extend
  `top-systems/tests/standalone_ids/arcade.rs` plus affected retail tests.
  Wrong geometry, media, revision or continuation must fail atomically.

## 5. Milestones

Each row is a proposed independently reviewable result. Board evidence
and confidence follow [§§3–7](README.md#3-namco-system-11), including
N 2054–2070 and Z 5984–6001,6070–6088 for fixtures. Start with
project-authored diagnostics and patterned devices. Use real sets only
with locally supplied, verified inputs. A missing required device keeps
a set at inventory status. Record firmware-led failures as such.

| Stage | Work and exit test |
|---|---|
| [ ] M0 shared extraction | Complete §3, keep retail identity and traces stable, register a test-only Arcade rig. Reach a GPU field from reset, run a RAM-fed MDEC transfer and restore mid-list with identical IRQs and pixels. |
| [ ] M1a System 11 bus | Boot a 4 MiB test program. Walk eight independent 1 MiB windows, ROM8(64) upper selector, AT28C16 even lanes and C76 shared range. Compare GP-11 v1 against GP-13 v2 graphics probes (U-5981, U-5990..U-5992). |
| [ ] M1b System 11 play | Implement M37702 CPU and C76 peripherals with real firmware and a reusable C352 chip. Track both interrupt inputs through a panel report, sound command and key-on. Check Tekken on the original PCB profile and Tekken 2 with matching populated C406 separately. Verify ADC contacts and four native outputs (U-5993). |
| [ ] M2a Capcom ZN-1 | Bring up vendor BIOS, input MCU, both CAT702 interfaces, parallel EEPROM, country ROM and fixed/paged reads. Check normal startup and mismatched-device errors. Use Battle Arena Toshinden 2 on COH-1000C for six actions and Street Fighter EX on COH-1002C for the second bank. |
| [ ] M2b QSound and ZN-2 | Trace command, NMI, port-zero read, INT, sample bank, DSP ready and serial pair. Regress CPS-2. Run Rival Schools on COH-3002C with the faster comparison clock. Check SPU pitch, independent status reads and video rate (U-5980, U-6000..U-6002). |
| [ ] M3a FX-1 | Start with Psychic Force. Check bank and watchdog on the same write, TC0140SYT reply/NMI/reset and Yamaha timer and channels. Add Zoom separately for RayStorm then G-Darius. Require busy transitions, FRAM retention, DSP upload and isolated dry/effect outputs (U-6003..U-6004). |
| [ ] M3b Konami GV | Test initiator selection, timeout, FIFO thresholds, DMA5, IRQ10, sense, audio track transition and serial seed. Compare first boot, warm save and wrong disk. Add Dead Eye gun and Simpsons Bowling counter/flash as separate kits (U-6020..U-6021). |
| [ ] M3c ZN variants | Prove TPS paging with SPU alone, then dual FIFOs and optional link. Exercise Raizing serial/bank coupling and separate command strobe. Test Atlus halfword command versus competing Yamaha IRQ. Verify each on its matching board. |
| [ ] M4a System 12 | Add H8/3002, C352, shared RAM arbitration, R4543, settings and ROM-board DMA. Use Tekken 3 and Soul Calibur populations. Establish the first writer at reset, exercise split bank registers, final transfer and external IRQ without patches. Compare COH-716 high RAM separately (U-6010..U-6012). |
| [ ] M4b System 12 kits | Prove JAMMA and JVS polling, sense, VBlank ADC, wheel and pedals, deterministic link loss, gun strobe, offscreen, lamps and recoil. Compare both monitor modes and restore during acquisition (U-6013). |
| [ ] M5a System 573 base | Boot POST, service watchdog, prove DIP boot order, paired flash and both card selects, timekeeper latches and JVS. Use Hyper Bishi Bashi Champ for flash-only startup and retained settings (U-6030). |
| [ ] M5b Installation | Add ATAPI packet phases, manual DMA5, disc change, install/game cassettes and ID devices as fitted. Test cold and interrupted install, later boot, wrong media and write protection. Verify Salary Man Champ serial lights and analog DDR panel timing (U-6031..U-6032). |
| [ ] M5c Digital audio | Bring up CPLD before FPGA, then DRAM ports, MAS3507D, DAC and lights. Check 5th Mix population and JVS reader. Measure frame-sync count, DAC count, input-to-light and input-to-audio delay through starvation, pause and restore (U-6033..U-6034). |

## 6. Verification and execution profiles

**Acceptance per population.** Record inventory, reset, POST, service,
attract, play, audio, restore and speed separately. For play require
a cold boot, service return, a single credit per pulse on each fitted
chute, Start, all declared actions, repeatable gameplay and a second
boot retaining an operator change. Audio requires native channel and
timing checks plus the host mix. A moving attract screen alone proves
none of the cabinet path.

**Automated witnesses.** For every bus, exercise both byte orders,
open lanes, exact end, one past end, reset while busy, cancellation
and competing grants. Place cuts one tick before, on and after a
transition. Compare an uninterrupted run, partitions and save/reload
for the ordered bus and IRQ trace, register and memory digests, field
parity and pixels, native pairs, host PCM indices and durable writes.
Include corrupt state, duplicate devices, optional disk gaps, invalid
clocks and a forced read error. Verify rejection preserves the live run.

**Observation.** Record PCB and firmware revisions, media hashes, seed,
DIPs, harness, profile, input timeline and first differing tick. Keep
game data, firmware, device secrets and memory captures out of commits,
issues and PRs. Report skipped external cases. Add side-effect-free
inspections for bus owner, bank latches, pending transfers, FIFO levels,
MCU deadlines, beam, audio and storage busy state in
`top-host-api/src/debug/family/arcade.rs`. Keep family commands there
and localized product text in `locales/<lang>/arcade.ftl`.

**Performance.** [PSX §6](../psx/plan.md#6-execution-profiles)
reports 0.37× real time for a retail Exact workload on an Intel N100.
It gives no cabinet throughput estimate. Measure reset, installation,
service, play and dense graphics or audio independently. Report host,
revision, elapsed guest time, CPU cost by component and missed output
deadlines. Keep host measurements outside deterministic execution.

Follow [VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md)
and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md).

1. Ship **Exact** alone initially. Run real processors and firmware.
   Do not preload unexplained RAM, synthesize device acceptance, force
   ready, skip polling at a known PC or slow a guest clock. Any proposed
   workaround requires a [hack record](../../process/HACKS.md).
2. After profiling, consider decoded R3000 blocks guarded by mapping and
   code invalidation, ROM DMA batches limited by the next bank write,
   contention, request change, IRQ or cut, and span rendering bounded
   by texture feedback, masking and scanout. Stop before the first
   unproved operation. Name the model and guard in each module, provide
   an off switch and test both guard success and forced failure against
   Exact on identical inputs. Keep title names out of dispatch.
3. **Play** may admit proved paths and accepted paths with a recorded
   decision and named comparison granularity. **Fast** may additionally
   admit disclosed approximations. Bind result-changing choices and
   consumed profile data to identity. Require a cold boot and separate
   incompatible slots. A proved disposable cache must be removable
   across a save without changing any future event.
