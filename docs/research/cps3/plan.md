<!-- SPDX-License-Identifier: MPL-2.0 -->
# Capcom CP System III (CPS-3) implementation plan

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `cps3`
- Board: `crates/top-arcade-cps3`
- Input: [hardware research](README.md), especially §§2–9
- Unknown range: U-5680..U-5719 in [RANGES.md](../../unknowns/RANGES.md)
- Status: M1 diagnostic driver integrated under Arcade. The security
  cartridge is modelled and the NoCD sets start. All commercial
  compatibility is **UNVERIFIED**. Disc installation is M2, and a set that
  needs it is refused.

## 1. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | Add one driver under [ADR-0075](../../adr/0075-arcade-family.md). | The same board runs disc and preinstalled profiles. |
| D2 | Start with `sfiii3n`, then `sfiii3`. | Both use six SIMMs and revision 990608, with distinct Japan NoCD and Europe CD cartridges [D 4416–4419](README.md#references). |
| D3 | Keep cartridge, installation source and writable chips separate. | A disc check can still occur after a successful install. NoCD still needs its own cartridge. |
| D4 | Reuse the folded SH7604 with board-specific timing and pin configuration. | The existing peripherals cover the comparison model. Exact SCU equivalence remains open. |
| D5 | Schedule on an Arcade grid of 175,000,000 ticks/s. | Seven ticks per CPU cycle preserves the internal scale. Save fractional phases for every asynchronous device. |
| D6 | Use one physical image per populated chip, accessed through bus views. | An erase must affect execution, display and sound consistently. Derived caches can be rebuilt. |
| D7 | Model first, fast second. | The exact hardware model defines every observable event and remains the comparison path. |

D1 follows the accepted architecture. D7 follows project policy. D2–D6 are proposed choices. Follow
[CONTRIBUTING.md](../../../CONTRIBUTING.md) and the [clean-room policy](../../process/CLEAN-ROOM.md).
Before coding each device, put its contract, numbered quirks, unknowns
and references with line ranges in its module header. Write tests from
that contract. Label model-only expectations `single-source`. Return
a typed unsupported-device error for a set whose devices are missing.
Keep media, keys and dumps out of fixtures and reports.

**Model first, fast second.** Build the exact SH-2, cartridge, SIMM,
PPU, 16-channel PCM and SCSI CD paths first, with explicit strobes,
deadlines and interrupt edges. An open hardware question stays visible
in that model. Only after the exact path passes its milestone may Play
or Fast derive a guarded optimisation from it. Never key a fast path
by title. For batching, cached blocks, wait-loop skips or wider sync
windows, prove that no intervening bus effect, observer, DMA, interrupt,
input or stop can distinguish the shortcut. Fall back before the first
uncertain edge. Differentially test each guard on both sides, including
mid-operation restore, against exact event, state, pixel and sample traces.

## 2. Crate map

| Location | Layer | Responsibility |
|---|---|---|
| `top-arcade` | family, existing | Append `BoardId::Cps3` with next free stable number and key `cps3`. Reuse driver, cabinet, screen, NVRAM and ROM-set types. |
| `top-sh7604` | chip, existing | CPU, interrupts, cache and on-chip DMA. Isolate time-domain assumptions and expose bus configuration as needed (§2.1). |
| `top-am29f010` | chip, existing | Audit the [command and timing interface](../../../crates/top-am29f010/src/lib.rs#L2-L82). The 128 KiB device has eight sectors. Reuse common logic only after separating its geometry, ID and polling rules from the 2 MiB Fujitsu profile. |
| `crates/top-arcade-cps3` | `layer = "family"`, M1 | Board timing, bus, cartridge interface, flash, settings, PPU, SS, PCM and later SCSI wiring. |
| `crates/top-machine-arcade/src/drivers/cps3.rs` | machine, M1 | Build profiles and region views, wire controls, sinks, state and reset. Add games to `drivers/mod.rs` and dispatch `ArcadeMachine::Cps3`. |
| `top-content`, `top-runtime`, `top-session` | host | Use Arcade whole-set discovery, validated media, launch, binding, save and confirmed output paths. Add missing hooks to Arcade once. |
| `top-scsi` and `top-disc` | libraries, existing | Asynchronous lines and commands, sector evidence, timeline, `CdMedia` and `FrameSource`. |
| `top-scsi-cdrom` | chip, existing | Timed target, drive profile, sense, transfer buffer and current command. |
| `top-arcade-cps3/src/scsi.rs` | family module, M2 | 33C93A initiator, register strobes and bus state. Extract a chip only if another board needs it. |

The machine composes both family crates. Neither family depends on the
other. Give the board typed immutable inputs and owned mutable storage.
Declare only foundation, chip, library and audio edges, commit the new
crate's lock entry and keep host file handling above `top-systems`.
Reuse the Arcade runtime, language files and library entry.

### 2.1. Prerequisites and timing

1. **CPU domain.** [Master requests](../../../crates/top-sh7604/src/master.rs#L1808-L1823)
   and [DMA requests](../../../crates/top-sh7604/src/dma.rs#L420-L436)
   construct `Time::md`. [FRT](../../../crates/top-sh7604/src/master.rs#L1665-L1673)
   also embeds a seven-tick scale. [ArcadeTimebase](../../../crates/top-time/src/arcade.rs#L29-L55)
   requires `DomainId::Arcade`. Parameterise request construction by
   immutable clock domain, including resumed line fills and DMA. Keep
   the existing seven ticks and default MD path. Check deadlines, pins,
   observer times, saved continuations and the stage reference against
   the existing 32X lockstep before integrating. No global retiming.
2. **Bus.** Audit [BSC storage](../../../crates/top-sh7604/src/peripherals.rs#L1044-L1052)
   against §3 of the research. Expose read-only width and wait fields
   where needed. Let the board split strobes, schedule WAIT and arbitrate
   CPU, DMAC, video and flash. Add missing refresh or DACK behaviour
   only with evidence. Exercise reset reads, fetches, operands, cache hits
   and direct-array execution separately with fast paths disabled. The
   original SCU remains a separate compatibility gate (U-5680).
3. **Scheduling.** Advance to the next transaction, input edge, DMA beat,
   beam transition, sample or drive event, respecting exclusive run limits.
   For each tick accumulate 42,954,545 units against 175,000,000 for the
   video crystal. Count 2,730 crystal periods per line, 264 lines per frame
   and 1,152 periods per nominal sample. Carry remainders across frames,
   including a half-dot phase in wide mode. Advance the 10 MHz controller
   and target on their own accumulators. The [drive library clock](../../../crates/top-scsi-cdrom/src/lib.rs#L116-L119)
   is 16,934,400 Hz (384 × 44,100). Physical drive timing remains
   provisional under U-5684. Compare deadlines
   before rounding. Record tie order in tests and revisit it with U-5691.
4. **Assembly.** [The initial machine](../../../crates/top-machine-arcade/src/run.rs#L21-L68)
   has a single kernel master, one optional battery slice and no disc.
   Keep the board as one outer master and arbitrate internally. Introduce
   a typed start payload for multiple save images and an optional CD while
   preserving the synthetic board's existing start and resource identity.
   Coordinate the host discovery and save prerequisites before M1.

### 2.2. State and persistence

**Proposal** under [ADR-0075 §2](../../adr/0075-arcade-family.md),
[ADR-0070 §§2.2–2.7](../../adr/0070-save-media.md) and
[ADR-0071](../../adr/0071-large-states.md). Paths below give the first
byte with the other three zero. Check tag availability at implementation.
Visit only active instances in path order. Keep the existing `ARCD`
machine and `ARC0` header at 0. Start new board chunks at version 1.

| Path | Tag | Scalars or continuation |
|---|---|---|
| 1 | `AC3B` | Clock phases, IRL latches, arbiter, pending bus strobes, banks, switches and counters |
| 2 | `SH2 ` (trailing space) | Existing chip layout including cache control, pipeline, timer and DMA continuations |
| 3 | `AC3V` | Beam, geometry, registers, list capture, palette and character transfer progress, partial RLE |
| 4 | `AC3A` | Gate, voice fields, integer and fractional positions, mixer phase |
| 5 | `AC3F` | Per-chip command phase, busy deadline, pending program or erase, EEPROM read latch |
| 6 | `AC3S` | Controller selector, FIFO, handshake, residual count and pending completion |
| 7 | `AC3D` | M2 target adapter, profile identity and drive state when fitted |

Extend the [state visitor](../../../crates/top-machine-arcade/src/state.rs#L26-L105)
and file admission together. Bind board number, epoch, grid, resource
table, DIP bits, cartridge profile, population and immutable assembled
digest including disc identity. Mutable contents stay outside identity.
Append layouts to `schemas/arcade.lock`, shared chip changes to
`schemas/shared.lock` and refresh `crates/top-systems/tests/standalone_ids/arcade.rs`.
Bump the affected chunk version or behaviour epoch on change. Test the
old synthetic identity unchanged.

- Assign stable `MemId`s by device and physical position. Use `Volatile`
  [MemBlock](../../../crates/top-state/src/memory.rs#L42-L86) for work and
  sprite RAM (512 KiB each), captured objects, 8 MiB character RAM,
  256 KiB colour, 32 KiB SS, CPU cache and CD buffer. Retain any pixels
  already committed in a partial field that future RAM cannot reproduce.
  Rebuild decoded tiles and host hunk caches. Stamp all writes, DMA included.
- Store both small memories as `Durable`. Under ADR-0070 S2 the motherboard
  93C46 (`cps3-eeprom`, raw 128 bytes) is console-owned. Key it by the
  CPS-3 cabinet model. Optional FRAM (`cps3-fram`, raw 512 bytes) is
  content-owned and follows the cartridge role. Test a cartridge swap
  before guest writes and verify only the FRAM image changes with it.
  Confirm the actual Arcade roles before freezing keys. No firmware writes.
- **NoCD** has 44, 52, 64 or 80 MiB of supplied flash. Use `MediaBacked`
  blocks over validated chip bases. Declare one content-owned family
  overlay for the assembled SIMM role (`cps3-simms`). Canonicalise
  changed cells in slot/chip order with offsets relative to their bases.
  Use the [XOR patch contract](../../../crates/top-state/src/memory.rs#L229-L318)
  and ADR-0070 `topw` envelope. Validate base, shape, lengths, order and
  checksum before applying any change. Never include unchanged source data.
- **CD** starts with fitted chips erased to FF on first use. These are
  writable hardware with no supplied flash base. Use `Durable` blocks and
  a content-owned, size-by-profile raw installed image (`cps3-install`)
  in physical chip order, tied to the selected installation medium.
  The CHD remains a read-only source. No disc overlay. Only completed
  flash writes enter the confirmed image. A state also keeps pending
  operations. A cold start sees the last persisted bytes, then firmware
  determines recovery. Never distribute installed images.
- Use the common confirmed-write and acknowledgement path, seat isolation,
  generation checks and detach-on-restore. Sealed sessions never write.
  Measure the working set, including the immutable base plus up to 80 MiB
  of mutable bytes, padded snapshot lengths and an install dirtying every
  page. Avoid copying flash per field. Under ADR-0071 §5.4 leave rewind
  off by default above 4 MiB until the measurement passes, then default
  to ten seconds. Respect an explicit player setting. Report the ADR-0071
  §5.5 row on x86-64 and ARM64 over at least 1,200 play fields. Require
  p99 capture ≤5% of a field and ≥5 seconds in 512 MiB.

## 3. Milestone 1 — NoCD boot, picture and sound

### 3.1. Catalogue and loader

1. Start with `sfiii3n` (§4 of the research). Record pinned provenance,
   length, CRC32 and SHA-1 for every chip. Verify the cartridge and
   forty separate members. Preserve each in a raw region with a stable
   slot/chip identifier. Construct views from the lane rules. Test both
   halves of a data pair, slot boundaries, absent chips and alias reads.
2. [The resolver](../../../crates/top-arcade/src/romset.rs#L291-L345)
   keeps parent disks until replaced and retains unrelated parent loads.
   Separate archive ancestry from recipe inheritance when boot media
   change. Provide a lookup-only parent for a complete child recipe,
   keeping current inheritance as the default. Test both directions
   with `sfiii3n` and `jojobar1` before admitting either. Review any
   shared contract change with the guardian.
3. Exercise merged parent, split and non-merged ZIP, 7z and loose sets
   through the whole-set hook. Default to the parent, allow `arcade_set`
   selection and resolve dependencies before assembly. Match by size
   and hashes across renamed files. Require identical fingerprints for
   equivalent packaging. Reject ambiguity, wrong chip sizes, overlapping
   loads, missing required parts and incompatible profiles at admission.

### 3.2. Synthetic board program

Use project-authored SH-2 source and labelled synthetic data with a test
cartridge fixture. Publish expected observations independently of the
driver. Keep this fixture unavailable to commercial recipes.

1. Fetch PC and SP, initialise a stack in work RAM and set the vector
   base. Mark progress with numbered RAM words. Exercise byte strobes,
   cache-through aliases, a stale line after DMAC, purge, timer compare,
   interval watchdog, sleep and coincident IRQ10/12. Each handler records
   the source and acknowledges its own port. Compare edge times and PC.
2. Fill small asymmetric tiles by CPU writes and all four documented
   DMA operations. Verify the §7 examples, bank boundaries, repeated
   pairs, clipping, transparent zero and palette indices on both sides
   of 10000. Draw all four maps between overlapping groups, then an SS
   glyph. Change the live list after capture and check two frames.
3. Play labelled ramps through all sixteen voices. Test step zero, half,
   unity and fractional carry, gate hold, off/on, loop overshoot, exclusive
   end, one-sided output and simultaneous peaks. Compare exact pre-mix
   sums, sample count and rendered hashes over different run slices.
4. Map active-high [cabinet input](../../../crates/top-arcade/src/cabinet.rs#L4-L50)
   to §5 ports. Walk each action, test, service, coin and start. Check
   lockouts, counter edges and adjacent EEPROM words across power cycles.

### 3.3. Exit criteria

- Boot the synthetic board through Arcade with no external media. Match
  uninterrupted execution after restore in a cache fill, between RLE
  tokens, at list capture, mid-line, and on a PCM loop boundary. Compare
  event, state, picture and audio hashes with observation on and off.
- With validated owner media, cold boot `sfiii3n` through its cartridge
  without a drive. Reach attract, coin up, start play, demonstrate both
  players, picture and stereo sound, then reset. Retain hashes and ticks.
  A skipped media run leaves commercial acceptance open at every milestone.
- Refuse a wrong profile or base before state mutation. Check a restored
  session leaves newer saves detached and both original archives unchanged.

## 4. Milestone 2 — CD installation and persistence

1. Declare `sfiii3` with a read-only `ChdKind::CdRom`. Search the ROM
   root in order for `<set>/<name>.chd`, `<parent>/<name>.chd` if a
   clone, then `<name>.chd`. Check the combined header SHA-1 against the
   declaration before accepting the disk digest. A matching header does
   not audit the hunks. Distinguish an incomplete host set from an empty
   tray on a running cabinet.
2. Reuse [host CHD admission](../../../crates/top-content/src/disc/chd.rs#L46-L60)
   and [streaming](../../../crates/top-content/src/disc/chd.rs#L887-L947).
   Share a header identity accessor if still needed. Validate v5,
   2,448-byte units, track order, 4-unit padding, pregaps, hunk bounds
   and CRC. Test cooked and raw Mode 1 and supported raw Mode 2.
   [The in-memory importer](../../../crates/top-disc/src/chd.rs#L1-L57)
   expects uncompressed GD-ROM. Pass `CdMedia` to the board. No codec
   change in `top-disc` is required for supported host streams. Extend
   its pure CD layout or sector evidence only if a verified fixture
   exposes a gap. Reject unsupported metadata, parent CHDs and corruption.
3. Implement the §4 initiator over [ScsiBus](../../../crates/top-scsi/src/bus.rs#L35-L65).
   Reuse [CdDrive](../../../crates/top-scsi-cdrom/src/lib.rs#L10-L82)
   and [Profile](../../../crates/top-scsi-cdrom/src/profile.rs#L12-L80).
   Drive REQ/ACK once per byte. Schedule with
   [clocks_to_event and run](../../../crates/top-scsi-cdrom/src/read.rs#L79-L155).
   Preserve [target state and buffer](../../../crates/top-scsi-cdrom/src/lib.rs#L467-L492).
   Test selection timeout, reset attention, request sense, inquiry, TOC,
   capacity, reads, short transfers and sector faults. LBA zero begins
   the program area. Apply the 150-frame offset once. Verify the actual
   command subset and timing under U-5684 before adding vendor behaviour.
4. Use a synthetic CD with asymmetric block numbers and a guest installer
   that identifies chips, erases, polls, programs and reads back across
   a sector boundary. Pause on ACK, mid-sector, in command entry and
   during erase. Test cancellation, power loss, wrong disc, torn save,
   disk write failure and restart from confirmed data. Compare unchanged
   CHD and archive hashes before and after each run.

**Exit.** A clean `sfiii3` installation from owner media reaches play
through guest SCSI and flash commands. Relaunch in a fresh session with
the same disc and persisted SIMMs and demonstrate a boot without another
install. Compare installed chip hashes only for verified matching revisions.
Check recovery after interruption, two independent seats, detached restore,
sealed runs and the M1 NoCD regression. Record emulated duration separately
from host time. Keep hardware timing provisional until measured.

## 5. Milestone 3 — six titles, widescreen and verification

- Admit the twelve exact profiles in [§4](README.md#4-simms-sets-and-installation)
  individually. Exercise raw transfers and zoom on `redearth`, eight-bit
  expansion and floor scroll on `sfiii`, portrait DMA and both aspect
  settings on `sfiii2`, full population on `sfiii3`, Stand, SS row scroll
  and effect pixels on `jojo` and `jojoba`. Confirm partial position 5
  and empty position 2 on the applicable boards.
- Extend the Arcade output adapter beyond a single static
  [ScreenSpec](../../../crates/top-arcade/src/video.rs#L12-L29).
  Report active bounds and display aspect on frame boundaries. Test
  `sfiii2` and `sfiii2n` through the operator menu, restart and restore
  on either side of a mode change. Preserve line cadence, display the
  full wide field and report the 495/496 edge question until settled.
- Use common debugger capabilities for SH-2 stepping and watchpoints.
  Put board inspection in `crates/top-host-api/src/debug/family/arcade.rs`.
  Expose beam, pending IRQs, transfer progress, flash modes, controller
  phase and PCM cursors. Inspection must never consume a FIFO, toggle a
  poll bit, change an EEPROM latch or acknowledge an IRQ.
- **Exit.** For each set record media and initial save digests, revision,
  cabinet settings, scripted inputs, checkpoint ticks, first divergence
  and confidence. Require cold and repeat boot, attract, start, gameplay,
  audio, service and deterministic restore. Repeat CD installs on each
  distinct population. Record skips explicitly. Do not claim pixel or
  timing accuracy where the ledger remains open.

## 6. Review and merge

This research change contains documentation and ledger entries only.
Check architecture, ledger metadata and whitespace. Require a read-only
review of citations, clean-room boundaries and milestone feasibility.
Resolve blockers, then require the GitHub Actions [merge gate](../../process/MERGE-GATE.md)
on the current merge with main. Implementation and its focused tests
belong to separately scheduled changes.

## 7. Running the diagnostic

Open an `.arc` file containing the exact ASCII line `TopEmu Arcade cps3_test`
and one LF. The same file can be a ZIP or 7z member or live in a
`cps3_test` folder. No owner media is required. The project SH-2 program
draws red dots over a background driven by the two players' contacts and
loops a stereo pulse. Hold Test during soft reset for 496 × 224, or release
it and reset for 384 × 224. Cabinet settings, cartridge FRAM and changed
SIMM cells use separate save files. The diagnostic has a dedicated cabinet
identity so it cannot change settings in a future retail cabinet.

The catalogue recognises every commercial set of the six titles: the regions
and revisions of `redearth`, `sfiii`, `sfiii2`, `sfiii3`, `jojo` and
`jojoba`, with a disc or preinstalled. The sets of a title share archive
search locations. Each recipe requires only its own sockets and disks. None
can select the diagnostic cartridge.
