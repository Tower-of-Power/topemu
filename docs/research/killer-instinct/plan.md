<!-- SPDX-License-Identifier: MPL-2.0 -->
# Killer Instinct 1 and 2 implementation plan

**Proposal under [ADR-0075](../../adr/0075-arcade-family.md).**
One Arcade driver, proposed key `kinst`, with three physical configurations.
[Hardware contract, confidence and open questions](README.md).
No support claim. The audit refers to
[TopEmu 2e19e69f4257be9a15838d8b08dcaac3ed11185d](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d/crates).
Paths in the audit are relative to `crates/`.

**First end-to-end test.** A project-authored reset program loads a
synthetic sector through the real task file, writes two different SRAM
pages, flips on vertical blank, strobes a DSP program that emits a ramp
and records a changed sector. Restore halfway through the transfer and
obtain the same interrupt edges, picture, audio and sector difference.
Repeat on the shuffled ports and the kit with the same disk fixture.
This exercises the features that distinguish the boards without any
commercial content.

## 1. Ownership

Keep `Family::Arcade`, `System::Arcade`, `ARCD`, slug `arcade` and
`DomainId::Arcade` (28). The board is large enough for a separate family
crate. The machine composes both family crates. Use static dependencies
and one dispatch per interval as in [CONTRIBUTING](../../../CONTRIBUTING.md).

| Proposed or existing owner | Layer and responsibility |
|---|---|
| `top-arcade` | Existing family. BoardId, recipes, signatures, DIP, panel and screen declarations |
| `top-arcade-kinst` | New family. Board profile, memory controller, SRAM/DRAM, raster, controls, kit interposer, device wiring, clocks and sector pool. Depends on the chips below and the existing `top-overlay` library |
| `top-r4600` | New chip. CPU, privilege, MMU, caches, instruction and bus continuations. Uses `top-softfloat` and shared pure operations |
| `top-mips3` | Proposed library. Only proven common instruction fields, arithmetic and address calculations. No clock, chip types, bus, dispatch, hooks or mutable machine |
| `top-adsp21xx` | New chip. ADSP-2105 first, ADSP-2104 next. Owns internal memories, execution, boot sequencer, interrupt controller, timer and serial ports |
| `top-dcs` | New chip. Shared Midway glue, external memory decode, ROM and SRAM interface, latches, reset, serial receiver and later SDRC. Knows neither DSP types nor a host CPU |
| `top-ata` | New chip. One parallel ATA disk target, task file, command phases, IRQ and PIO. A descriptor supplies drive data, an external port supplies sector transactions |
| `top-machine-arcade` | Existing machine. Validates resources, joins cabinet to board, advances it, publishes events, enumerates state and implements restore |
| `top-content`, `top-runtime`, `top-session` | Host admission, verified media, launch, save attachment, retained writes and presentation through `top-systems` |

Declare layers and allowed dependencies in each new manifest. No chip
depends on another chip. No KI family dependency on `top-arcade`, N64,
Dreamcast, kernel or host. The machine translates generic cabinet data to
local pins. Use disjoint owner fields and short-lived borrowed adapters.
A chip emits requests or pin changes, the family connects them, and
completion occurs at the scheduled edge. No direct callbacks from one
chip into the other's execution loop. Record any new cross-family
contract in an ADR before adopting it.

Transfer [the study](README.md) to the implementing module headers
(`//!`), retaining overview, maps, numbered quirks, unresolved IDs,
confidence and pinned file/line citations. Tests cite the particular
rule and label single-source expectations. Write from that spec and
independent fixtures under the [clean-room policy](../../process/CLEAN-ROOM.md).

## 2. Processor and sound reuse

### R4600 decision

**Build a sibling chip.** The [CPU comparison](README.md#2-r4600-mips-iii-and-the-vr4300-boundary)
shows why changing frequency and byte order cannot work. Turning every
VR operation into a variant switch would mix N64-tested rules, in-flight
state and serialized cache shapes. Extract a pure operation only when
both processors have a caller and a common test. Leave the VR public
surface, N64 continuation identity and `N6CP` layout unchanged.

| Inspected under [top-vr4300/src](../../../crates/top-vr4300/src) | Action and acceptance |
|---|---|
| `decode.rs:2–13,341–400,503–665`, `alu.rs:2–47`, `branch.rs:2–50` | Extract field parsing, defined word/doubleword results, arithmetic traps and branch target calculations behind VR re-exports. Keep legality, WAIT, COP access, undefined operands, delay retirement and timing in each chip. Compare old/new VR traces before admitting the second caller |
| `memory.rs:2–20`, `bus.rs:2–21,57–85,117–150`, `cache.rs:7–48,239–260,311–313` | New little-endian lanes at every width, including fetch, floating loads and LWL/LWR, LDL/LDR and store partners. Use byte enables without a read-modify-read on side-effecting ports. Retain all 36 physical bits up to board decode |
| `cp0.rs:16–119,459–532`, `segment.rs:2–30`, `tlb.rs:2–73,213–235` | New CP0 register masks, revision, full PFNs, C attributes, 48-pair and two micro-TLBs. Test non-global ASIDs, paired G, page masks, high PFN, invalid/modification/refill vectors, Wired=47 and timer wrap. Never mask an index with 47 |
| `fpu.rs:2–56`, `interlock.rs:24–114`, `decode.rs:616–665` | Reuse deterministic soft arithmetic. Define R4600 NaN, exception, FR and conversion policy separately. Issue with resource and result-ready times. Test hazards on either side of HI/LO availability, FP overlap, CP0 slips and exceptions before writeback |
| `step.rs:2–44,69–104,327–400`, `blocks.rs:1–44` | Keep the idea of resumable parts. Replace whole-line effects with request, accept, beat, restart and retire events. No N64 idle loop or decoded block assumptions. Compare arbitrary split execution with uninterrupted execution |

Use two-way tags, parity and FIFO state, independent I and D contents,
store-buffer forwarding, noncoherent aliases, write-through allocation,
dirty eviction and a four-doubleword write buffer. Time the first returned
doubleword separately from final completion. With two indexed ways
resident, hit the older one, then insert a third and verify FIFO behaviour
on D. Check VA13 index selection, both tag operations, exceptions in
branch delay slots, WAIT wake, LL/SC failure after exception, masked
IP2/IP3 and simultaneous IP7. For the RAM diagnostic, execute warmed
instructions while overwriting backing bytes through the uncached alias,
then invalidate and observe replacement. The diagnostic failure in K is
a known limit of the comparison source [README §2, quirk 2].

### Independent DSP and DCS chips

There is no ADSP-21xx or DCS chip in the audited tree. Use the
[PM/DM map and handshake](README.md#5-dcs-sound-computer) as the first
joint contract. Derive a DSP instruction-level specification from Analog
Devices' architecture and part manuals before completing the ISA. P in
the study is initial single-source evidence.

- **DSP** owns 24-bit PM, 16-bit DM internal storage, boot byte assembly,
  register banks, arithmetic flags, rounding, saturation, multiplier and
  accumulator, shifter, both address generators, circular and bit-reverse
  addressing, PC/status/loop/counter stacks, interrupt masks and nesting.
  Capture inputs to multifunction operations before committing their
  parallel results. Test negative modifiers, wrap, MAC ties, simultaneous
  PM/DM accesses, delayed external completion, idle and return from IRQ.
- **DCS** owns the externally shared 24-bit store once. It offers
  width-specific PM/DM accesses, boot bytes, input-empty/output-full,
  IRQ2 level and a serial-data sink. Device variants select memory
  wiring, acknowledge mode, sample lanes and controller presence. Only
  the KI family turns host bit transitions into reset or latch events.
  The DSP timer and SPORT1 own transfer deadlines and wrap IRQ.
  The board feeds their serial data into the DAC. Save partial words
  and channel phase. Never inject PCM on a command write.
- **Cross-board test** drives the same 2K board with synthetic KI and
  MKII host adapters. Compare DSP-visible transactions and native PCM.
  Then verify Wolf's 8K apertures, independent DM and PM latch access.
  Drive a second test with the 2104, 16 MHz, explicit acknowledge,
  SDRC page changes, distinct left/right impulses and Zeus I/O ASIC
  transactions. The Zeus family owns its ASIC, FIFO connection and
  channel swap. Test that changing SDRC cannot affect a 2K instance.
  Keep Seattle's 2115 and RAM boot variant outside this first scope.
- Qualify each combination independently. A passing KI firmware boot
  says nothing about an MK4 boot. Publish the shared chip tests before
  a second driver claims support. Do not select hardware from a guest
  command, instruction address or game title.

## 3. Arcade admission, disk and saves

### Resolve the actual board

[Driver registry](../../../crates/top-arcade/src/driver.rs) `driver.rs:9–42,82–154`
and [assembly](../../../crates/top-arcade/src/romset.rs) `romset.rs:17–65,98–129,265–285,299–332,351–411,451–511`
already support parent resolution, lane replacement, erased holes and
declared disk identities. Add the next available stable board ID at
implementation, a `romset/kinst.rs` and `top-machine-arcade/src/drivers/kinst.rs`.
Use the following immutable configuration axes.

| Recipe | Parent | Controls | Drive | Inline device |
|---|---|---|---|---|
| `kinst` | none | original | small | absent |
| `kinst2` | none | dedicated | large | absent |
| `kinst2uk` | `kinst2` | original | large | kit |

Use one stock U98 at zero, `MainCpu`, 512 KiB Raw. Override this slot
for the kit, inheriting sound and disk. Local duplicate loads would
require every revision. Add explicit selection before additional U98
revisions. For `AudioCpu` assemble eight `Byte16Low` sockets 0x200000
bytes apart in a 16 MiB ff-filled region. Confirm boot byte order and
empty banks at boundaries. Attach one required writable `ChdEntry`
with `RegionId::Disk`, `ChdKind::HardDisk` and the [declared identity](README.md#1-board-population-and-media).
Use exact sizes, CRC32 and SHA-1 for ROM membership. No key, console
BIOS, generic RTC or battery region. Keep recognized unsupported
combinations inventory-only with typed errors.

### Close the HDD gap

1. **Discovery.** [top-content](../../../crates/top-content/src/arcade/mod.rs)
   `arcade/mod.rs:33,80–94,378–411,505–550` and `arcade/tests.rs:175–215`
   already locate set, parent and root disks in order and check header
   SHA-1. The merged-child scan excludes all disk layouts. Extend it to
   check a child's required disk alongside its sockets. Exercise named
   directories, 7z, split, merged, non-merged and renamed members, a
   missing disk, wrong first candidate and an explicit `arcade_set`.
   Keep the ROM pool limit independent of disk capacity.
2. **Decode.** [Host CHD](../../../crates/top-content/src/disc/chd.rs)
   `disc/chd.rs:2–21,176–204,441–487,794–868` already uses the `chd`
   dependency. Reuse its bounded hunk handling where independent of CD
   geometry. [top-disc](../../../crates/top-disc/src/chd.rs) `chd.rs:2–24`
   imports uncompressed GD-ROM. [top-gdrom](../../../crates/top-gdrom/src/lib.rs)
   `lib.rs:2–40` handles Sega packet commands, optical motion and DMA.
   Neither implements a hard disk. Use a separate host HDD reader.
   Validate GDDD cylinders, heads, sectors and bytes per sector with
   checked products against logical size. Require 512-byte sectors.
   Validate optional IDNT separately [H]. Reject unsupported parents,
   malformed metadata, invalid maps, corrupt hunks and short final sectors.
3. **Handoff.** [Arcade runtime](../../../crates/top-runtime/src/family/arcade.rs)
   `family/arcade.rs:158–210,367–401` consumes the resolved members and
   drops the disk paths. Keep the descriptor and `rom.{i}` roles. For the
   first implementation decode the read-only base once into shared
   immutable bytes in a stable `disk` role, carry validated geometry and
   identification alongside it, and pass a mount through `prepare`,
   `ArcadeSession` and the machine constructor. Verify actual hunk data
   and logical digest before launch. The header check alone is admission.
   Keep the base out of rewind, snapshots and mutable RAM. Measure peak
   memory on KI2, especially during decode. A later streamed source must
   produce identical sectors and fault ordering.
4. **Protocol.** The family translates the sparse register selects and
   kit readback [README §4]. `top-ata` sees standard device pins. Keep
   command, geometry, selected target, BSY/DRQ deadlines, IRQ latch and
   mask, transfer direction, address/count and current word. Test CHS
   rollover, LBA28, zero count, status versus alternate status, in-flight
   reset, word 255, read/write errors and absent device. Log unsupported
   commands on real-media runs. Establish identity fields from evidence
   before enabling a stock recipe [U-6310]. No successful-boot patch.
5. **Persistence.** ADR-0075 calls the per-game difference a `.dif`.
   [ADR-0070 §2.6](../../adr/0070-save-media.md) and
   [save_names.rs:10–13,118–123](../../../crates/top-runtime/src/save_names.rs)
   prescribe `.topw` for overlay files. Propose the existing TOPW sector
   format and generated name. Clarify that naming difference with the
   architecture guardian before shipping. No second writer or implied
   MAME differencing-file compatibility.

Use [top-overlay](../../../crates/top-overlay/src/lib.rs)
`lib.rs:2–13,38–85,138–247` with 512-byte sectors, fixed slot budget
chosen from write traces, sorted XOR differences and removal on return
to base. A full pool fails a new write visibly and leaves prior sectors
intact. Preserve replacements in a full pool. Record the capacity in
the state layout. Use `SaveForm::Sectors(512)`, a content-owned role,
base `MediumId` and `attach_sector_overlay` with its protection byte
[`save_media/overlay.rs:21–90,100–122`](../../../crates/top-runtime/src/save_media/overlay.rs).
Bind the file to the actual base digest and length, scope holders by
game/cabinet so the kit and dedicated cabinet do not share bookkeeping.

Use the multi-save attachment flow in
[`family/arcade/cps3.rs:23–98`](../../../crates/top-runtime/src/family/arcade/cps3.rs)
and extend [session](../../../crates/top-session/src/arcade/mod.rs)
`arcade/mod.rs:42–59,112–161,291–306,432–459`. The usual first NVRAM
slot cannot describe a disk. Keep working and confirmed images separate.
Publish only retained changes, acknowledge by generation and detach on
a divergent restore. Test retry, power cycle, rewind, wrong base, malformed
index and concurrent cabinets. Verify the source CHD digest never changes.

## 4. Scheduling, cabinet and state

**Grid proposal.** Use 300,000,000 Arcade ticks/s for the nominal
[hardware clocks](README.md#3-physical-map-and-video). One CPU cycle
takes 3 ticks, 50 MHz reference 6, DSP cycle 30, dot 48, 31.25 kHz
sample 9,600 and 48 kHz output sample 6,250. A line takes 19,488 ticks,
VBlank begins 4,677,120 ticks after visible origin and a frame takes
5,086,368 ticks. Supply refresh 6,250,000/105,966 and a 320 × 240
visible rectangle in 406 × 261 totals, Rot0. Derive serial deadlines
from the actual divider. Carry integer remainders for any non-integral
rates. No host clock, random phase, decoder throughput or thread timing
enters simulation.

[DriverInfo](../../../crates/top-arcade/src/driver.rs) `driver.rs:44–78`
and [video.rs:7–32](../../../crates/top-arcade/src/video.rs) cover fixed
rate and geometry. Keep the existing single board master and exclusive
cut in [run.rs:2–3,20–25,34–176,188–203,220–249](../../../crates/top-machine-arcade/src/run.rs).
A cut T has processed events with tick less than T. Publish the picture
on the final consumed tick of the interval. VBlank is an independent
electrical edge. Use checked wide deadline arithmetic.

**Initial tie order for experiments.** Apply external inputs and reset,
settle already accepted bus completions and ATA phase changes, fetch
the scan sample and update blank levels, advance DSP timer and SPORT,
then sample IRQs and issue the next DSP and CPU parts. Queue effects
of newly issued requests for their commit edges. On a simultaneous
host post and DSP consumption, let the read consume the previous value
before the new post. A coincident SRAM commit precedes fetch. Keep these
choices visible in trace tests and revise with U-6301, U-6320 and U-6330.
Do not advance through an unobserved MMIO access, even within a line.
Test arbitrary single-tick stops, same-tick reset and a pending IRQ
across a wait. Change the board epoch if observable ordering changes.

**Cabinet and output.** [cabinet.rs:2–55,62–120](../../../crates/top-arcade/src/cabinet.rs)
has active-high directions at 0–3, buttons 4–9 and Start 10. Permute
to [the KI ports](README.md#6-cabinet-persistence-and-supervision) and
invert once. Use both `DipBank` values and coin 1–4, test, service 1 and
tilt. Add typed door, bill and volume levels through the panel extension
pattern in `run.rs:220–246`. Keep switch levels replayable. Check coin
meter writes separately from credited inputs. Put family-specific probe
methods under `top-host-api/src/debug/family/arcade.rs`.

The [driver sink](../../../crates/top-machine-arcade/src/drivers/mod.rs)
`drivers/mod.rs:109–121` accepts pixels and stereo samples. Convert
5-bit components deterministically at presentation. Verify the raw
15-bit image first. Resample native mono with saved phase and filter
history, then supply identical left/right samples. Check emitted position
against `PcmBatch.first` at arbitrary cuts and across restore
[`top-session/src/arcade/mod.rs:308–354,438–456`](../../../crates/top-session/src/arcade/mod.rs).
A disabled sink changes no machine event.

### Identity and restore

Extend `REGISTRY` and closed `ArcadeMachine` arms in
`top-machine-arcade/src/drivers/mod.rs:49–104,123–249`. Extend
[`state.rs:24–99,181–298,305–499`](../../../crates/top-machine-arcade/src/state.rs)
for the active driver only. Proposed paths omit trailing zeros.

| Path | Saved fields |
|---|---|
| 0 | Existing ARC0 header, tick, driver ID and first DIP bank |
| 1 | KI profile, second bank, panel, outputs, reset lines, schedule, pending grants, SRAM and DRAM |
| 2 | R4600 registers, CP0/1, reservation, delay/exception, Count phase, TLBs, tags, parity, dirty lines, replacement bits, buffers and outstanding transaction |
| 3 | Beam, page latch, fetch and partial frame, blank level and publication position |
| 4 | ATA task file, deadline, interrupt, PIO cursor and partial write. Rebuild read data from bound medium and cursor where possible |
| 4.1 | Durable overlay pool and protection. Base bytes stay external |
| 4.2 | Kit only, selection, both nibbles and count |
| 5 | ADSP registers, stacks, DAG, PM/DM, boot progress, interrupt and timer phase, serial and autobuffer progress |
| 6 | DCS external SRAM, bank, latches, reset, serial receiver and DAC state |
| 7 | Output sample counter, resampler phase and history |

The two continuation slots can carry CPU and DSP revisions. Bind board
profile, epoch, clock and tie revision, resource fingerprint, switches,
assembled digest, validated disk identity/geometry, drive identity
provenance, processor revisions and execution profile. Only hash actual
configuration inputs. Paths and archive ordering are irrelevant. Overlay
content is mutable state. Validate identity, lengths, indices, phases,
device population and deadline relations before mutating live state.
Reject cross-loading the two KI2 boards even with identical disks.

Choose unique tags when implementing, append board layouts to
`schemas/arcade.lock`, shared ones to `schemas/shared.lock`, and update
`top-systems/tests/standalone_ids/arcade.rs`. Preserve existing witnesses
and check N64 identity after each extraction. Bump affected chunk versions
or behaviour epochs on change. Never serialize host pointers or caches of
decoded code or CHD hunks.

## 5. Milestones and acceptance

| Stage | Deliverable | Exit evidence |
|---|---|---|
| 0 | Specifications and synthetic programs | Independent expected values for bus, CP0, raster, DSP and sector tests. Trace vocabulary includes tick, source, address, width, mask, IRQ and phase |
| 1 | Pure MIPS helpers, sibling R4600 and board bus | VR regression and identity unchanged. Boot from a generated U98, exercise both cache ways, overwrite live SRAM instructions and handle timer/blank IRQs |
| 2 | Fixed raster, two maps and cabinet | Unique pixel at each corner and first pixel after every stride, bit 15 ignored, both pages and padding checked. All DIP positions and service chords covered |
| 3 | ATA PIO, CHD admission, overlay and kit | Read a synthetic hunk boundary, interrupt during blank, restore during DRQ and write back. Verify selection, repeated reads, wrap and return to master only on the kit |
| 4 | ADSP-2105 and 2K DCS | Assemble short and full boot programs, change bank and reboot, prove PM/DM aliasing, busy/ready transitions, timer nesting, sample order and wrap. Repeat through a T-Unit fixture |
| 5 | Arcade assembly and state | Run the opening end-to-end fixture on all three populations. Whole, partitioned, rewind and restored runs agree on edge log, state, picture, audio and durable differences |
| 6 | External stock validation | Record each population separately against known media identities. Exercise cold boot, service tests, pricing, attract transitions, two-player action, repeat reset and retained audits |
| 7 | Shared sound extension | Qualify Wolf and Zeus cases from §2 with independent programs. Freeze the shared API only after proving both acknowledge models and both channel arrangements |

Stages 3 and 4 can proceed independently after the pin contracts exist.
Land each reviewable change with focused tests. Keep real recipes
unverified until their own results exist. Reserve U-6300–6309 for CPU
and motherboard, U-6310–6319 for disk and retention, U-6320–6329 for
raster and cabinet, U-6330–6339 for DCS. See the [open measurements](README.md#known-unknowns).

### Verification and execution profiles

- CI uses project-authored programs and generated sectors exclusively.
  External runs skip explicitly without owner-supplied media. Record
  hashes, revision, board selection, DIP levels, initial save digest,
  elapsed simulated ticks and discrepancy summaries. No assets, keys,
  dumps or captured sector data in the repository or reports.
- Compare stock runs against the pinned references in [the study](README.md#references).
  Record exact options including CPU execution mode, clock, frameskip,
  sound shortcuts and image identity. Exclude modified boot programs,
  speedups and HLE transfers as timing evidence. Compare masked event
  streams at common boundaries. Diagnose the first differing transaction
  before comparing whole frames. Hardware measurements supersede a
  single-source model. Reproduce the documented CPU test, sound general
  test, switch test, colour patterns, disk check and burn-in
  [A 13–17, B 18–22, C 19–22]. K's RAM-test failure is no pass criterion.
- Follow [VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md)
  and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md).
  Start with Exact only. Any optimization needs a named model, guard,
  disable switch, fallback before side effects and differential tests
  over identical inputs, bus traffic, interrupt order and restored state.
  A line batch must stop before a page write or visible SRAM commit.
  A block decoder must respect the I-cache image and invalidation. An
  audio batch must stop before a latch, timer, memory conflict or wrap.
- Play may admit proved paths and explicitly accepted paths with recorded
  evidence. Fast may add disclosed approximations. Bind result-changing
  choices to identity. Never key correctness by title, PC or media hash.
  No idle skip, canned identification, rendered scene or native audio
  command stands in for missing hardware. Register any workaround under
  [HACKS](../../process/HACKS.md). Measure sustained full speed only after
  the event and state comparisons pass.
