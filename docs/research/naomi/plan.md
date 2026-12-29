<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega NAOMI and NAOMI 2 implementation plan

- 2026-12-29 · proposal under [ADR-0075](../../adr/0075-arcade-family.md)
- Based on the [hardware research](README.md) and [Dreamcast plan](../dc/plan.md)
- Audited `main` at `d79af118325487d6eec73b6ed0bfba3e159c77a5`.
  File and line references below are from that tree, relative to `crates/`.
- [Reserved range](../../unknowns/RANGES.md) U-5840..U-5899.
  No board ID, chip tag, schema, runtime feature or crate is allocated here.
  All proposed milestones and commercial results are **unverified**.

## 1. Decisions and dependency graph

| # | Proposal | Reason |
|---|---|---|
| D1 | One `BoardId::Naomi`, key `naomi`, under Arcade. Configure generation, boot revision, media stack, panel, links and role separately. | The same generation can boot different media. A clone can change PCB. |
| D2 | Build `top-arcade-naomi` as a large family. Join it to `top-arcade` in `top-machine-arcade`. | [ADR-0075 §1](../../adr/0075-arcade-family.md) places the registry and hardware on separate branches of the graph. |
| D3 | Share the SH-4, Holly, rasterizer, sound, Maple and drive at chip or format boundaries. Preserve the Dreamcast profile and its identity. | [ADR-0060](../../adr/0060-dreamcast-family.md) already separated these parts. Its board, tick grid and state paths are console-specific. |
| D4 | Run one main CPU on either generation, plus a separate SH-4 when a DIMM is fitted. Give each CLX2 its own storage and interrupt banks. | [Research §1, 5 and 7](README.md) identifies the duplicate devices and their real buses. |
| D5 | Release Exact first. Use native firmware on programmable devices, synthetic diagnostics and deterministic software rendering. | A known image hash establishes identity. It cannot supply the result of a running device. |
| D6 | Register capabilities separately for inventory, successful assembly, executable hardware and observed play. | A CHD header, an ID readout or a valid game archive alone cannot qualify a cabinet. |

Dependency arrows mean “depends on”. Names in parentheses describe work
to add. Only the machine connects the registry to the board.

```text
top-content / top-runtime / top-session
  -> top-systems::arcade
       -> top-machine-arcade (drivers/naomi.rs, state and output)
            -> top-core
            -> top-arcade (driver, recipes, DIP and save declarations)
            -> top-arcade-naomi (board, clocks, buses and population)
                 -> top-sh7750, top-holly, top-pvr2, top-pvr2-format
                 -> top-aica, top-arm, top-maple, top-eeprom-93c46
                 -> top-gdrom, top-disc, top-z80, top-m68000
                 -> (I/O MCU, PIC, ELAN and link chips), top-audio
top-holly, top-pvr2 -> top-pvr2-format
(ELAN chip) -> top-pvr2-format, top-softfloat
top-gdrom -> top-disc
```

Follow [CONTRIBUTING.md](../../../CONTRIBUTING.md). Declare layers and
permitted metadata edges with each implementation. No chip imports a
chip. No family imports another family for convenience. Neither
`top-dc` nor `top-machine-dc` appears in the NAOMI dependency graph.
The CPU-facing bus belongs to the board. Libraries hold pure data and
arithmetic. The machine owns the kernel composition, deadlines at cuts,
state visitors and sinks. The host resolves paths, supplies immutable
media and handles persistence through `top-systems`.

Keep the existing Arcade declaration, `Launch::Family` and runtime.
Put family debugger operations in `top-host-api/src/debug/family/arcade.rs`
and localised text in `locales/<lang>/arcade.ftl`. A shared API change
needs an ADR before implementation. This includes any new cross-family
media handoff or video contract. Use the existing contracts first.

## 2. Dreamcast reuse audit

[Dreamcast D1–D19](../dc/plan.md#decisions) and its historical pause
describe milestones. The accepted ADR's “not started” assembly entry
also predates the code. The following is a source audit. “Reuse” means
the implementation exists for the listed operation. It makes no claim
of arcade qualification.

### 2.1. Processor, map and time

| Location at the audit base | Reuse today | Required change or separate board work |
|---|---|---|
| [top-sh7750 chip](../../../crates/top-sh7750/src/chip.rs#L90-L126), `chip.rs:149–224,304–386,530–597` | `Sh7750::power_on(mode, version)`, reset, `part`, interrupt sampling, DMA unit, horizons, separate core/bus/module clocks, aligned little-endian `External` accesses including 32-byte bursts | Instantiate with measured straps and version per PCB. Route GPIO, serial and IRL separately per CPU. `External` reads return data synchronously. Reserve service before entering a part or add a resumable request boundary for a denial discovered on decode. Never execute a side effect twice on retry. |
| [top-dc map](../../../crates/top-dc/src/map.rs#L8-L20), `map.rs:74–126` | Physical mask and the classification of console windows provide comparison vectors. | Write the NAOMI decoder in the arcade board. Console RAM wraps at 16 MiB, wave decode ends at `009FFFFF`, VRAM at `047FFFFF/057FFFFF`. Console folding loses the second CLX2. Replace flash with SRAM, G1 task file with board ports and console expansion handling with fitted hardware. |
| [top-dc board](../../../crates/top-dc/src/board.rs#L67-L142), `board/access.rs:57–105,193–275`, `board/dma.rs:46–99` | Width-aware bus, memory lending, request and burst tests can supply shared fixtures. | The actual board owns flash, one CORE, one drive and a partial drive unit. Keep its profile, flash generation, firmware search and wiring in DC. NAOMI owns pending G1 grants, selected endpoint, data latches, EEPROM pins and reset tree. |
| [top-machine-dc](../../../crates/top-machine-dc/src/lib.rs#L2-L45), `console.rs:63–119,180–229,263–306`, `machine.rs:277–279`, `schedule.rs:15–32,150–177,205–270`, `state.rs:46` | The cut discipline, render snapshots, DMA scheduling and tests are a design reference. | Console state includes drive motion, disc set, controllers, VMUs, hard-coded allocations, deadlines and a console wiring digest. Implement a new Arcade adapter. Retain the ordering principle of ADR-0060 §4 and explicitly version new ties. |
| [top-time](../../../crates/top-time/src/arcade.rs#L1-L53), `lib.rs:105–116`, `top-dc/src/timing.rs:32–45` | `DomainId::Arcade = 28`, `ClockRatio` and `ArcadeTimebase` already support driver rates. | Keep `Dc = 23` and its 199.5 MHz conversion intact. Use the grid in §4 and saved rational phases. |

Use [the SH-4 study](../dc/sh4.md) for instruction forms, exception
priority, MMU, banked FPU and timing limits. Carry over the project
vectors for delay-slot faults, cache-line fills, store queues and
atomic TAS.B. Repeat with a denied transfer and different CPU-local
RAM patterns on the DIMM. A second CPU needs another complete on-chip
state, never a shared timer, TLB or exception register file.

### 2.2. Graphics and DMA

| Location | Reuse today | Prerequisite |
|---|---|---|
| [top-pvr2-format](../../../crates/top-pvr2-format/src/texture.rs#L75-L77), `texture.rs:139–179`, `region.rs:141,242`, `param.rs:1080–1092` | Packet fields, region/object entries, twiddling, mip and palette calculations | Add a pure geometry value for capacity, bank selection, page and wrap. Current `SIZE` and `BANK_SIZE` are 8 and 4 MiB. Keep old entry points as DC defaults. Audit the fixed-width encoded fields independently. |
| [top-holly VRAM](../../../crates/top-holly/src/vram.rs#L47-L92), `ta_bin.rs:129–132,790–806`, `ta_dma.rs:7–48,92–102`, `vo.rs:140–151`, `yuv.rs:77` | TA parsing, binning, YUV, SPG, video output, lists and channel 2/sort engines | Carry geometry through CPU, TA, YUV, direct and display accesses. Check pointer base plus relative word fields. Preserve encoded widths unless independently contradicted. Give A and B separate register files and input continuations. |
| [top-holly bus DMA](../../../crates/top-holly/src/bus_dma.rs#L199-L258), `bus_dma.rs:396–422,459–481,581–629`, `sb.rs:105–116,139–176` | Register bank, request/commit split, progress and interrupts | Current allowed ranges encode console 2 MiB sound and 8 MiB graphics windows. Parameterise reachability for each direction and endpoint. Review low length bits before masking away a tail. Reuse the G1 channel with the board supplying data, normal bit 14 and external IRQ tracked separately. |
| [top-pvr2](../../../crates/top-pvr2/src/scene.rs#L38-L42), `scene.rs:114–131,182`, `texture.rs:184`, `frame.rs:139–160`, `readout.rs:35–79`, `params.rs:130` | Software ISP/TSP, shading, texture formats, tile evaluation, packing and scanout math | Add geometry to the snapshot and every address consumer, including list walk bounds, texture fetch, render target and scanout. Changing only allocation still aliases the high half. Use separate frozen inputs and ordered writeback per chip. |
| [top-dc graphics](../../../crates/top-dc/src/graphics.rs#L30-L90), `top-machine-dc/src/console.rs:263–306` | Register projection, snapshot construction and ordered tile collection describe the seam. | Move a pure register image into the format library if needed. Let Holly export fields and the renderer consume them. A library cannot mention Holly or own a bus. Keep workers and sinks outside the library. |

Preserve [the pixel study](../dc/pvr2.md) and the [ADR-0060 correction](../../adr/0060-dreamcast-family.md#correction-2026-12-24--reference-for-the-picture).
Sega's specified arithmetic takes precedence over `refsw-offline` for
the shared stages. A Flycast host screenshot cannot settle guest
readback, translucent tie order or dual-chip ownership. Keep the
existing DC estimate of 1,024 bus clocks per region in its own profile.
The current console collects writes at start and schedules three ends
together. Measure write visibility separately for the arcade board.

### 2.3. Audio, Maple and media

| Location | Reuse today | Prerequisite |
|---|---|---|
| [top-arm ARM7DI](../../../crates/top-arm/src/arm7di.rs#L1-L58), `top-dc/src/sound.rs:37–96,181–230` | Little-endian ARMv3 configuration, ARM60 execution engine and state, reset and FIQ semantics | Keep ARM and AICA as sibling chips. Each family supplies a bus. Factor pure mapping and access rules into AICA. Retain ARM time debt and recheck FIQ sampling at host accesses. |
| [top-aica](../../../crates/top-aica/src/arm_bus.rs#L49-L75), `lib.rs:118`, `play.rs:324`, `dsp.rs:380–410`, `common.rs:9–27,316–334` | Slot, envelope, filter, DSP, mixer, RTC and timers. Sample and DSP reads already consult the backing length. | ARM decode still reduces modulo 2 MiB. Pass physical wave geometry to decode, debug reads and writes. Verify size control, high DMA address, inhibit bits, slot and DSP wrap on 8 MiB. |
| [top-dc sound wiring](../../../crates/top-dc/src/sound.rs#L13-L53), `sound.rs:258–324,338–375` | Register byte handling, sample ordering and cross-CPU tests | Move chip-owned DMA stepping into AICA with a caller-provided memory port if timing is exposed. Today's transfer is immediate. The 512-clock budget is provisional. Neither implies zero contention. |
| [top-maple](../../../crates/top-maple/src/frame.rs#L93-L183), `device.rs:39–95`, `top-holly/src/maple.rs:332–435`, `top-machine-dc/src/maple.rs:34–68,142–211` | Raw header byte, address and payload encoding, DMA table, trigger, timeout and parity handling | `Command::from_byte` only recognises the console set. `Device::request` takes a raw byte but immediately returns a typed reply. Add a raw, resumable frame endpoint for MIE with partial reply, silence and timeout. Preserve the existing controller and VMU API. |
| [top-gdrom](../../../crates/top-gdrom/src/lib.rs#L6-L42), `drive.rs:266–305,360–388,488,714,801` | Task file, packet handling, waits, motion, sense and sector DMA where the drive agrees | Put this drive behind the DIMM PCI IDE bridge. Supply an arcade drive profile, bus-master bursts, IRQ and timing. Exclude DC lid policy and boot assumptions. CompactFlash needs a separate ATA target. |
| [top-disc](../../../crates/top-disc/src/chd.rs#L48-L104), `top-content/src/disc/chd.rs:92–114,632–715,1048–1110,1708–1709` | Shared GD density/track layout, uncompressed import, host CHD geometry, sector decoding and existing fixtures | Expose validated read-only media to the driver through the handoff in §3. Sending a compressed archive directly to the in-memory uncompressed importer loses this distinction. |
| [top-eeprom-93c46](../../../crates/top-eeprom-93c46/src/lib.rs#L1-L44) | ×8 and ×16, pins, pending writes and deadline | Instantiate per fitted part, configure timing and pin order. X76F100 and SPI EEPROMs need separate models. |

Use [AICA R-04](../dc/aica.md) for the FIQ service sequence, dual
pending banks, DSP ring, envelopes and ADPCM looping. Use [Maple R-06](../dc/maple.md)
for table stride, framing, gun patterns and timeout diagnostics.
A controller's measured turnaround is evidence only for that controller.

### 2.4. New board work

| Proposed owner | What must be built |
|---|---|
| `top-arcade-naomi` | Physical decode, power and reset, bus grants, G1 word latches, plain and M1/M2/M3/M4 media profiles, flash, serial IDs, protected device interfaces, counters and buffers |
| Board I/O modules, `top-z80` and dedicated MCU profiles | 315-6146 memory, UART, GPIO and IRQ logic, JVS serial line and sense chain. Use existing Z80 semantics only after instruction and timing comparison. The Type 1 TMP90PH44 requires its own compatible core. An installed TLCS-900 cannot be assumed compatible. |
| DIMM assembly in the board | Second `top-sh7750`, 315-6154 windows, PCI grants, FLEX IDE, 315-6322 SDRAM, mailbox, DES interface, PIC16C62x device and GPIO, module SPD, PCnet and timestamped Ethernet peer |
| Proposed `top-elan` chip | Queue, command and geometry execution, local memory requests, transforms, lighting, clipping and emitted packets. Return requests to the family for memory, CLX2 and IRQ access. |
| NAOMI 2 board module | Two sets of Holly and renderer state, broadcast and channel 2 arbitration, IRQ merge, macro-tile routing and final scanout |
| Link and station modules | Shared multiboard windows, UART, optical board with `top-m68000`, ARCNET controller and role-specific cabinets. Separate state for each sensor, card, actuator and port. |

Start new single-board routing inside the family. Extract an independent
chip when its register contract and tests stand alone. Coordinate the
shared geometry, wave RAM, G1 and MIE interfaces with the Atomiswave
study before freezing them. Avoid speculative sibling-family edges.

## 3. Arcade integration and media

### Registry to running machine

1. **Declare.** [top-arcade driver](../../../crates/top-arcade/src/driver.rs#L9-L119)
   currently ends at Model1 ID 7. Append the next free stable ID at
   implementation. Add `DriverInfo`, `GameDef` and reviewed recipes,
   plus auxiliary BIOS and device sets in the existing `DriverRegistry`
   ([machine registry](../../../crates/top-machine-arcade/src/drivers/mod.rs#L18-L105)).
   Identify each boot revision and region by digest. Resolve one
   compatible choice per required slot. A list of dependency sets
   means required dependencies, not alternative BIOSes.
2. **Resolve.** Reuse [romset.rs:17–128,334–408,414–510](../../../crates/top-arcade/src/romset.rs)
   and [top-content arcade:450–549](../../../crates/top-content/src/arcade/mod.rs#L450-L549).
   Support directory, ZIP and 7z, split, merged and non-merged sets.
   Use `arcade_set` for a clone. Use `archive_parent` for lookup-only
   inheritance when PCB or boot medium changes. Validate member size,
   CRC32 and SHA-1 even if renamed. Preserve flags and erased holes.
   Missing mandatory firmware, missing device program, unsupported
   readout form and bad disk identity need distinct diagnostics.
3. **Assemble.** Allocate typed roles for boot, cartridge sockets,
   MIE and I/O programs, auxiliary firmware, local security device,
   serial defaults and disk. `MainCpu`, `Key`, `NvramDefault`, `Disk`
   and stable `Other(u16)` IDs exist. Validate expected sizes, ordering
   and role uniqueness before creating the board. Apply a documented
   word swap once at the media boundary. Pair 16-bit lanes at base
   and base+2 using `Group` width 2, skip 2. `Reload` rewinds a member.
   It cannot reproduce a copy from an already interleaved region.
   For repeated data, distinguish actual board aliases from inventory
   layout. Represent the former in decode. If a reviewed recipe needs
   the latter, add bounded region-copy semantics with overlap, ordering,
   clone replacement and digest tests.
4. **Attach the disk.** `ChdKind::GdRom` already exists. The host
   searches set, parent and root, compares the header SHA-1 and returns
   `Resolved.disks`. A header check does not audit all hunks.
   [top-runtime arcade:158–210,362–406](../../../crates/top-runtime/src/family/arcade.rs#L158-L210)
   currently carries a descriptor and `rom.N` bytes only. The resolved
   disk paths disappear. Keep them host-side, pair verified disks with
   their stable region IDs even when optional entries are absent,
   and carry a validated immutable disc attachment through preparation,
   session and machine start. Start with a bounded resident fixture
   through the existing byte handoff. For large compressed images use
   the host disc reader and a deterministic frame source. Specify the
   attachment lifetime, changed-source check and typed read fault
   before admitting real discs. Test a valid header with a bad late
   hunk. Never include a path in machine identity or open a CHD writable.
5. **Start.** Add a boxed cabinet in [drivers/mod.rs:109–133,200–251](../../../crates/top-machine-arcade/src/drivers/mod.rs#L109-L133),
   a typed adapter in `drivers/naomi.rs` and construction, reset,
   input, output, advance and horizon handling in
   [run.rs:34–176,185–203,220–246,354–387](../../../crates/top-machine-arcade/src/run.rs).
   Match the closed enum once per interval. Validate the recipe against
   assembled regions before any execution. Reject an inventory-only
   profile even when an archive passes all its checks.
6. **Expose the cabinet.** [CabinetInput](../../../crates/top-arcade/src/cabinet.rs#L7-L60)
   has four digital players and coin/service switches. Reuse those
   and the driving extension pattern in `run.rs:225–240`. Add typed
   axes, relative counters, pointers with validity, panel rows, card
   actions and latched outputs at cuts under [ADR-0065](../../adr/0065-controls-pointers-and-vibration.md).
   Define dead zones, calibration, inversion and polarity by wiring.
   Keep the physical motor disconnected. Test its command and return
   path using a deterministic load fixture.
7. **Publish fields.** [DriverInfo:44–79](../../../crates/top-arcade/src/driver.rs#L44-L79)
   derives boundaries from fixed rates. [ArcadeSession:142–195,225–230,308–333](../../../crates/top-session/src/arcade/mod.rs#L308-L333)
   uses those boundaries. The sink has a frame and optional width,
   without field parity or view ID. Keep those defaults for existing
   drivers. Add a path driven by actual SPG field completion, capable
   of changing geometry within a run. Re-evaluate the next event on
   timing writes. Preserve parity, native raster, active rectangle
   and per-station view under [ADR-0063](../../adr/0063-video-frame-contract-views-interlace-rasters.md).
   Keep the raw display before cabinet rotation. Bound a no-sync run
   by a host cut without inventing a field.
8. **Persist.** [NvramDecl](../../../crates/top-arcade/src/nvram.rs#L3-L19)
   supports multiple parts. The general [runtime path:38–61,417–453](../../../crates/top-runtime/src/family/arcade.rs#L417-L453)
   attaches the first entry. [Session:49–61,142–158,291–306](../../../crates/top-session/src/arcade/mod.rs#L142-L158)
   has additional board-specific handling. Add stable save IDs for
   32 KiB backup, each EEPROM, writable flash, RTC and removable cards
   under [ADR-0070](../../adr/0070-save-media.md). Bind cabinet and
   station ownership explicitly. Use defaults only on first attachment.
   A failed part must not overwrite healthy parts. Keep dirty and busy
   state separate from bytes committed to storage.

### Representative fixtures

The set and PCB evidence is `single-source` [N in the study](README.md#references).
The tests and order are proposed. Use only local verified material.
Keep inventory facts and authored wiring decisions separate under the
[knowledge policy](../../process/CLEAN-ROOM.md#third-party-data-in-the-repository-owner-delegation-2026-12-17).

| Case | What it distinguishes | [N] lines |
|---|---|---|
| `csmash` and `csmasho` | Program socket, erased gap, data beginning at `00800000`, parent/clone and two-button cabinet | 360–361, 4004–4018, 11730–11731 |
| `gram2000` | M1, paired words from `01000000` and a repeated 12 MiB span. Verify scatter before any alias. | 5185–5212, 11725 |
| `mvsc2` and `mvsc2u` | M1 versus M2 despite the archive relationship. Exercise a complete child recipe. | 5781–5792, 5815–5840, 11841–11842 |
| `asndynmt` | M4, four 64 MiB sockets and a distinct PIC readout role. Audit separately from execution. | 668, 7419–7432, 11789 |
| `hotd2`, `alpilot`, `f355` | Alternate BIOS dependencies, gun and multiboard profiles | 358–359, 3164–3172, 11669–11675 |
| `ikaruga` | Read-only GD, separate device program, rotated display | 9207–9218, 11989 |
| `vstrik3c` and `vstrik3` | NAOMI 2 cartridge versus GD with separate boot paths | 10298–10306, 10809–10819, 11814, 11899 |
| `vf4`, `sgdrvsim` | NAOMI 2 GD and three linked NAOMI 2 M4 cabinets respectively | 10777–10783, 10848–10857, 11830, 11909 |

## 4. Scheduling and identity

### Grid and cuts

**Proposal.** Start from the nominal rates in [research §2](README.md#2-revisions-clock-sources-and-startup)
and the 200 MHz alternative calculated in ADR-0060 §2. Use
`ClockRatio::new(529_200_000_000, 1)` in Arcade. Jump between due
edges. A tick is a unit of time, never an iteration budget.

| Edge | Ticks | Regression witness |
|---|---:|---|
| 200 MHz core | 2,646 | 200,000,000 clocks per second |
| 100 MHz bus / 50 MHz modules | 5,292 / 10,584 | Keep independent phases during waits |
| 27 / 13.5 MHz pixel | 19,600 / 39,200 | 858 × 525 full-rate periods give 8,828,820,000 ticks |
| 33.8688 MHz sound input | 15,625 | 768 periods per output pair |
| 44.1 kHz / 48 kHz | 12,000,000 / 11,025,000 | 44,100 native and 48,000 host pairs per second |
| Maple 2 Mbit/s / JVS 115,200 bit/s | 264,600 / 4,593,750 | Count framing, gaps and turnaround separately |

Two 22.5792 MHz periods span 46,875 ticks. Save the half phase, as
well as rational remainders for RTC, UART sources and separately
measured peripherals. Use checked wide intermediate products. A
64-bit absolute tick spans just over 403 days. Reserve headroom for
the longest pending operation and reject a target beyond the safe
horizon without state changes. Change timing by board epoch and
timebase revision. No change to Dreamcast's domain or horizon.

**Tie revision 1, proposed.** Consume only events strictly before the
cut. Keep a pending edge at the cut for the next interval. At equal
time, apply scheduled input and reset edges, beam transitions, completed
graphics and sound work, media and serial edges, bus commits, timer
and interrupt updates, then eligible CPU parts. Break unresolved ties
within a class by stable instance path. Publish events caused by a
commit before sampling the affected line. Distinguish arbitration
priority from this deterministic tie rule. Start with DMA ahead of a
new CPU grant and never split the locked portion of TAS.B. U-5843,
U-5850 and U-5870 are hardware tests of the choices.

Retain outstanding addresses, enables, read data, accepted destinations
and next eligible edge per bus. A blocked request cannot block a local
timer. Give the DIMM processor its own local bus, with shared order at
the mailbox, bridge and game-memory ports. Keep all boards of one
physical stack within one driver timeline. Separate cabinets use
[ADR-0040](../../adr/0040-multi-machine-bench.md) endpoint scheduling
and explicit rate conversion. Raw Arcade ticks from different machines
cannot be compared. Serialize in-flight traffic and restore a linked
checkpoint as a unit.

### State layout

[Current machine adapter](../../../crates/top-machine-arcade/src/state.rs#L35-L99)
already has multiple drivers. Extend `DriverConfig`, `Parameters`,
active scalars, block visitation, validation, positional and file
codecs (`state.rs:191–298,329–456,487–550`). The current three DIP
bytes and two continuation words are bounds to check, not places to
truncate a topology. Bind a versioned population descriptor and
continuation identities in canonical path order. Preserve existing
layouts and byte sequences.

Proposed path notation below uses `b` for a board within a stack and
`i` for a part index, both starting at zero. Confirm unused tags at
implementation. Enumerate only installed instances.

| Path | State |
|---|---|
| `[0,0,0,0]` | Existing `ARCD` machine's `ARC0`, board ID, tick and DIP byte |
| `[1,0,0,0]` | Proposed `ANMB`, stack configuration, tie revision, scheduler, links and pending outputs |
| `[2,b,0,0]` | Board RAM, backup, grants, clocks, input latches and reset phases |
| `[3,b,i,0]` | SH-4 continuation, MMU, caches, on-chip devices and DMAC, i=0 main and i=1 DIMM when present |
| `[4,b,i,0]` | A or B Holly, TA, interrupts, rendering and VRAM. Keep any still-observable frozen input. |
| `[5,b,0,0]`, `[5,b,1,0]` | AICA, DSP, wave RAM, RTC, mixer and independent shared ARM state |
| `[6,b,i,0]` | G1 latches, cart controller, bounded buffers, device and serial parts |
| `[7,b,i,0]` | DIMM SDRAM, bridge RAM and windows, mailbox, IDE, drive, NIC and firmware execution state |
| `[8,b,i,0]` | MIE, JVS nodes, EEPROM shifters, wire phases, ADC, counters, reader mechanics and outputs |
| `[9,b,0,0]` | ELAN RAM, partial record, linked stream, matrices, lights, waits, outstanding destinations and combiner |
| `[10,b,i,0]` | Multiboard or comm CPU, UART, station RAM and link transfer state |

Give each memory block one owner. Count 56 MiB of principal writable
RAM on NAOMI and 104 MiB on NAOMI 2 before media boards, snapshots
or peripherals. A 512 MiB DIMM adds 532 MiB including local and
bridge RAM. Measure peak resident and rewind cost before adding more
stations. Use dirty pages, immutable media attachments and rebuildable
caches. A partial buffer whose bytes affect future reads is state.

Bind machine, board, epoch, clock, resource table, all DIP and jumper
choices, topology, effective firmware, chip revisions, media digest,
initial clock policy and execution identity. Reject mismatches before
applying any bytes. Archive paths and mutable battery contents stay
outside the fingerprint. Append new board layouts to `schemas/arcade.lock`,
shared chip layouts to `schemas/shared.lock`. Preserve `schemas/dc.lock`
and the existing ARM chunk. Version changed layouts and bump behaviour
epochs where appropriate. Extend [the Arcade witness](../../../crates/top-systems/tests/standalone_ids/arcade.rs)
and preserve [DC's layout and launch identity tests](../../../crates/top-machine-dc/src/state_tests.rs#L35-L90).

## 5. Milestones

Each row is a proposed mergeable stage. Before a device lands, move
the relevant evidence into its `//!` header with overview, register map,
numbered quirks, known unknowns, pinned source lines and confidence
under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). Write the tests
from the contract. Track synthetic, owner-media and hardware results
separately. An absent external fixture is a skip, never a pass.

| Stage | Depends on | Deliverable | Exit evidence |
|---|---|---|---|
| M0 | Audit | Shared refactors and immutable DC baseline | Both memory geometries, unchanged DC traces, state and restore |
| M1 | M0 | NAOMI 1 plain cartridge and synthetic Arcade driver | Reset to a self-test picture and native audio through G1, both monitor modes |
| M2 | M1 | MIE, JVS, EEPROM and standard cabinet | Local BIOS service loop, enumerated I/O and saved settings |
| M3 | M1, M2 | Cartridge populations and specialist panels | Distinct M1/M2/M4 fixtures through input, DMA and reset |
| M4 | M1, M2, disk handoff | GD-ROM and DIMM | Local firmware load through PCI IDE, mailbox, host reboot and G1 transfer |
| M5 | M4 | NetDIMM and CF | Offline network boot, interrupted load and retained-state tests |
| M6 | M0, M3, M4 | NAOMI 2, ELAN and dual CLX2 | Per-chip traces, combined scanout, cartridge and GD paths |
| M7 | M2, M3, M6 | Multiboard, optical links and satellites | Synchronous local replays, failure recovery and multi-view restore |
| M8 | Qualified stages individually | Debugger, reproducibility and performance | Published per-population evidence and gated optimisations |

### M0 — shared changes first

- [ ] Capture project-authored Dreamcast reset, exception, TA, sound,
  Maple and disk fixtures with machine identity, event order and
  output hashes. Exercise arbitrary cuts before touching shared code.
- [ ] Introduce the format geometry value, then carry it through Holly,
  renderer and snapshots in one tested sequence. Compare every byte
  lane around 4, 8 and 16 MiB boundaries using both paths. Include
  texture sampling, linked lists, YUV, render-to-texture and scanout.
  Verify U-5841's candidate addresses and retain the DC round trip.
- [ ] Add wave RAM decode and DMA reachability parameters. Test
  adjacent samples above 2 MiB and at the final byte via ARM, SH-4,
  DSP, voice fetch and G2. Verify reset, inhibit, FIQ and independent
  pending banks with the [AICA vectors](../dc/aica.md).
- [ ] Test G1 readiness and retry with a synthetic stalled endpoint,
  and Maple continuation with a raw vendor command. Keep the console
  drive and pad adapters passing their original tests. Require no DC
  fingerprint change for behaviour-preserving extraction.

### M1 — plain cartridge

- [ ] Assemble a synthetic set through the real registry with an
  original SH-4 boot stub, word-ramp cartridge and ARM program. Boot
  from reset. Copy to the upper 16 MiB using PIO and DMA. Check a
  translated fault, fixed and advancing positions, aligned burst,
  tail, busy and interrupt clear. Repeat from a mid-burst state.
- [ ] Exercise the first and last byte of every RAM block and each
  image edge. Distinguish SRAM from flash writes. Confirm that a
  debugger peek changes neither a serial pin nor the next word.
- [ ] Build a TA scene through channel 2 and a store queue. Assert
  list placement, render status, framebuffer readback, both monitor
  timings, native stereo ramp and a full second of clock counts.
  Publish Arcade file and positional witnesses for the synthetic board.
  This stage makes no claim that a standard BIOS can complete JVS setup.

### M2 — service mode and standard I/O

- [ ] Execute an original controller program, then the verified MIE
  firmware on the model. Compare a Maple request across a buffer
  boundary, reset, timeout and IRQ acknowledgement. Verify both
  serial EEPROM organisations and a save halfway through programming.
- [ ] Bring up the Type 1 MCU with a pin-level test and supplied
  firmware. Drive the JVS line through reset, address assignment,
  identification, capability discovery and multi-command reports.
  Include a bad check byte, escaped check byte, stalled node and
  two-node chain. Reject a double coin on repeated reads.
- [ ] With local boot firmware enter service mode and exercise two
  players, tilt, coin, test, service and analog sweeps. Change one
  setting, reboot and confirm persistence. Remove the I/O board and
  record the diagnostic. Require the firmware path for the real
  cabinet gate. A protocol fixture qualifies only its own tests.

### M3 — populated cartridges and specialised cabinets

- [ ] Admit each socket layout separately. Test the §3 fixtures, a
  stack, erased holes, priority at an alias and a changed PCB in a
  clone. Check serial part presence and reset while a transfer is open.
- [ ] Compare authorised device I/O at transaction boundaries for
  M1 DMA, M2 live register and RAM traffic and M4 PIO/DMA. Require
  matching material and a working device model. Exercise missing and
  mismatched devices. Keep NRS, Namco, unverified M3 populations and
  readout-only sets inventory-only until their own contracts pass.
- [ ] Add Type 2, rotary, driving, gun, mahjong, serial touch and card
  profiles as independent fixtures. Verify row selection, analog
  extrema, off-screen transition, card capture/write/eject and a reset
  during each. Then cover keyboards, output boards and hopper variants.
  Qualify each cabinet only with its required attachments.

### M4 and M5 — media board

- [ ] Validate search precedence, wrong parent disk, optional holes,
  wrong PIC type, missing firmware, changed hunk and density boundary.
  Run both local SH-4s with disjoint test programs. Assert bridge bank
  aliases, IDE descriptor progress, independent IRL2/IRL3, simultaneous
  mailbox writes, host reset and a first G1 burst with no host drive access.
- [ ] Use a supplied GD set and board firmware for the M4 gate.
  Record service status, media-ready time, host fetch, first programmed
  frame and stable input loop. Cut inside drive motion, a partial sector,
  SDRAM transfer and either side of mailbox acknowledgement. Compare
  256 and 512 MiB, cold load, host reset and missing media.
- [ ] M5 adds versioned network capability, NIC registers, descriptors
  and a deterministic offline peer. Replay a synthetic transfer with
  delayed, dropped and duplicated frames. Check abort, retry and warm
  start. Independently test the CF path with the correct option firmware.
  Keep wall clocks, sockets and live services outside the machine.

### M6 — dual graphics

- [ ] First boot the original single-CLX diagnostic on the second
  board with B disabled. Enable B, write distinct sentinel patterns
  to both chips and exercise each broadcast class. Mask A and B at
  different levels and acknowledge in both orders. Deny B one grant
  and assert exactly one accepted burst per target.
- [ ] Submit pass-through, linked and nested streams. Check a basis
  transform, positional versus parallel lights, material masks,
  near-plane crossing, fan restart, modifiers and both texture sources.
  Include bad extent, cycle, reset, blocked wait and full queue.
  Compare local memory, emitted parameters and each TA before pixels.
- [ ] Run U-5874's overlap and blank tests and compare both VRAM
  readbacks with scanout, including a timing change mid-field. Keep
  unmeasured combiner policies labelled. Qualify separately with
  `vstrik3c` and `vstrik3`. A single rendered frame cannot establish
  correct routing.

### M7 — interconnects

- [ ] Run a two-position shared-bank diagnostic, then a three-view
  fixture with independent boot, RAM and raster. Save on either side
  of publication, disconnect a slot, reset a secondary and rejoin.
  Verify source, ordering and per-position view hashes.
- [ ] Run the 68000 from uploaded test code. Verify endian lanes,
  bank and status, bidirectional G1 traffic, local IRQs, packet loss
  and peer reset before adding a three-node optical fixture. Capture
  station settings and motor feedback separately.
- [ ] For ARCNET, document controller, node map and protocol from
  U-5882 before qualifying main, live, backup and terminal roles.
  Reject a topology with mismatched roles or missing mandatory media.
  Require a replay across a coordinated save with frames in transit.

## 6. M8, verification and execution profiles

**Evidence ladder.** The clean-room baseline has no NAOMI row at the
audit base. Propose the study's pinned MAME revision for PCB population,
ports and register traces and Flycast for comparison on the paths it
covers. Use the explicitly stated divergences in the study. For example,
compare the coherent VRAM hypothesis with hardware, and never infer
dual-CLX correctness from a single-store renderer. Keep [Dreamcast D1](../dc/plan.md#decisions)
for shared behaviour subject to ADR-0060's picture correction. Tag
one-source expectations `single-source`. A named board capture may
promote only what was actually observed.

- [ ] Add a side-effect-free Arcade debugger view for CPU parts, each
  CLX interrupt bank, list positions, G1 owner and progress, MIE queues,
  JVS sense, DIMM mailbox, ELAN command offsets and link phase. Redact
  device secrets and payloads. Compare the first differing edge before
  comparing the final frame.
- [ ] For every stage compare uninterrupted execution with deterministic
  cut schedules, save/restore before and after each grant, hard and soft
  resets, rejected state loads and recovery after a media fault. Verify
  CPU-visible registers, active instance paths, hashes of mutable pages,
  IRQ order, field and sample counts and subsequent state digest.
- [ ] Record revision, hardware population, firmware/media hashes,
  reference settings, clock and tie revision, starting state, input
  script, stop condition and result for each comparison. Archive no
  copyrighted bytes, dumps, decrypted content, keys or PIC data.
  CI uses synthetic fixtures. A commercial row requires a local report
  with boot, service, input, video, audio, persistence and reset results.
- [ ] Profile CPU, rendering, sound, DIMM storage and additional
  stations separately, including peak memory, rewind cost and
  throughput on an ordinary host. Measure headroom with observers
  off and repeat with tracing on for equivalence.

Follow [VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md)
and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md).
Exact is the only initial offer. The current Arcade session reports
Exact even though its kernel observer is named `Play`
(`top-session/src/arcade/mod.rs:308–333`).

| Profile | Admission | Example proof or refusal |
|---|---|---|
| Exact | Reference model only | Run the firmware, observable transfers and software rendering. No skip to media-ready or service replies. |
| Play | Proved or explicitly accepted paths after qualification | Batch independent bursts only up to the next competing grant, observer, IRQ, mapped boundary or cut. Compare every committed byte and timestamp against scalar service. |
| Fast | Also permits disclosed approximations after a separate decision | A coarser contention model that moves a timer observation needs a quantified difference and its own identity. None is proposed for release here. |

For each optimisation name the replaced model, guard, class and switch.
Test hits, misses and both transitions from identical states, including
mid-transfer restores. Fall back **before** an unguarded effect. Tile
workers may consume immutable inputs only with deterministic collection
and identical guest-visible pixels. An instruction cache must invalidate
on DMA writes, translation, mode, breakpoints and code changes. A
firmware shortcut requires a running model and equivalence evidence.
Never choose correctness by title, reduce guest clocks or let host
thread timing select a winner.

Proved paths must preserve movies and states with the switch off.
Accepted paths require a recorded comparison granularity and proof
debt. Bind result-changing profiles and data into identity, disclose
differences and require explicit selection under ADR-0076. Missing
knowledge belongs in [the ledger](../../unknowns/README.md).
Register any actual workaround under [HACKS](../../process/HACKS.md).
No workaround is introduced by this plan.

Implementation PRs follow the [merge gate](../../process/MERGE-GATE.md)
with focused tests for the changed chips, both families and identity
witnesses. The research PR changes documentation only. Its local
checks are `python3 tools/arch_lint.py` and
`python3 tools/unknowns_index.py --check`.
