<!-- SPDX-License-Identifier: MPL-2.0 -->
# Hyper Neo Geo 64 implementation plan

**First demonstration.** Run a project-authored reset program through
the shared VR4300. Copy a pattern from a synthetic DG1 cartridge, show
that a stale CPU cache line survives DMA, then write one tile through a
TLB mapping above 512 MiB. Save between eviction and refill and verify
the same pixels and IRQ trace on replay. This exercises the two largest
reuse risks before any commercial firmware is needed.

[Hardware study](README.md) · [Arcade contract](../../adr/0075-arcade-family.md)
· [U-6390..U-6449](../../unknowns/RANGES.md). Proposed work only.
No numeric driver ID, resource ID, state tag or dependency is allocated.
Paths and line references below use [TopEmu
2e19e69f4257be9a15838d8b08dcaac3ed11185d](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d/crates)
under `crates/`. Hardware evidence and confidence carry over from the
study. Performance, firmware boot and compatibility remain unverified.

## 1. Ownership and dependency boundaries

Use the single Arcade registration, slug `arcade`, domain 28 and
driver key `hng64`. A launch selects a cartridge recipe, region,
interface kit, harness, switch positions and link configuration. Keep
the Korean BIOS independent of the four cabinet configurations.
Start with a two-player LVS-JAM and Export combination for its smaller
input surface. Include both Samurai titles on IOJ and JAM as a check
on the distinction between PCB and software identity.

| Owner | Scope and dependencies |
|---|---|
| Existing `top-arcade` family | Board ID and static metadata, recipes, signatures, region assembly, switch and persistent-device declarations. No behavior of SNK chips. |
| New `top-arcade-hng64` family | Main and secondary buses, clock ratios, arbitration, interrupt sources, kit wiring, card views, scanout and analog routing. Own board-specific SYS, video and link logic initially. Compose chip instances through concrete ports. |
| Existing `top-vr4300` chip | Shared integer, FPU, CP0, TLB, caches and request boundaries. Reuse its `top-softfloat` library. No N64 family, board scheduler, PIF, RSP or RDP dependency. |
| New `top-v53` chip | V33A-class CPU and V53A peripherals, vectored interrupt unit, timers, serial, wait/refresh and DMA. Share pure decoding and flag operations with `top-x86`. Leave external page latches and command paths on the board. |
| New `top-l7a1045` chip | Register protocol, voice state, sample addressing, DMA pins and digital output buses. Supply RAM/ROM access via a port. A second consumer could be an Akai board (study D 5–24). No embedded V53 dependency. |
| New `top-tlcs870` chip | TMP87PH40AN CPU, GPIO direction and latch reads, serial, timers, interrupt priorities, ADC and package memory map. The family supplies firmware, serial device, dual-port RAM, analog samples and external interrupt edges. |
| Link subsystem | Audit `top-z80` for instruction reuse. Compose a compatible core with Kawasaki mapping, interrupts, timers and RAM in the family only if timing can be expressed. Otherwise add a KL5C80 chip using common pure decode helpers. Model COM20020 and the FPGA interface separately. |
| Existing `top-machine-arcade` | Join both families, translate metadata to values, schedule to cuts, deliver output and encode state. Add `drivers/hng64.rs`, registry entries and one boxed `ArcadeMachine` arm. |
| Host through `top-systems::arcade` | Content lookup, firmware selection, cabinet mapping, saves, session, debugger, presentation and optional rendering executor. |

Follow [CONTRIBUTING](../../../CONTRIBUTING.md) and
[ADR-0075 §§1–3](../../adr/0075-arcade-family.md). Neither family depends
on the other. Chips may use libraries and foundation crates. No chip
depends on another chip. See `top-arcade-model1/Cargo.toml:10–31`.
Review a shared contract change by ADR before implementing it. When a
device lands, move the behavioral contract into its `//!` header with
map, numbered quirks, open IDs and pinned citations. Keep wiring in the
board header. Write independent fixtures from that contract per
[clean-room policy](../../process/CLEAN-ROOM.md).

## 2. VR4300 audit

The [N64 design](../n64/plan.md#73-vr4300-cpu-26-tickets) explains the
interpreter boundary. The delivered [chip](../../../crates/top-vr4300/src/lib.rs)
already exposes the needed state and most transactions. These findings
refer to `top-vr4300/src/` unless indicated.

| Area | Usable now | Change or proof required |
|---|---|---|
| Execution and reset | `lib.rs:11–27,72–125,155–180`, `step.rs:19–44,220–255`. `Cpu::new(prid)`, reset vector, soft reset, NMI, branch delay, interlock, FPU and exceptions. | Supply part revision from the board. Verify error-level return and delay-slot EPC. Watch exceptions and enabled COP2 are incomplete. Surface unsupported execution at its precise cut. |
| Straps | `cp0.rs:95–119,280–292,495–528` fixes Config to `70066460` plus BE and the low nibble at cold reset. Its top ratio field is binary 111. | N pp. 55, 152–153 gives **001** for the reported 3× part. Introduce a typed reset input for EC, preserving the existing N64 default and read-only bits on writes and resets. Test two CPUs concurrently. Do not select an N64 PRId merely by frequency. |
| Endianness | `bus.rs:56–88`, `cache.rs:229–265,309–313` implement big-endian data. This matches the reported boot mode. | Config.BE is writable and Status.RE exists. The bus and cache lane contract remains big-endian. Test BE changes in legal uncached initialization, user reversal, unaligned merges and fetch versus data (N pp. 152–153, 170). Extend shared semantics for alternate modes before claiming them. Board-local V53 and link lane conversions remain independent. |
| Translation | `segment.rs:86–146`, `tlb.rs:2–16,61–113,159–207`, `step.rs:544–605` support paired pages, ASIDs, dirty/valid, cache attributes and 32-bit physical output. | Reach `20000000`, `60200000` and `C0000000` via mapped pages and wide uncached windows. Test refill, invalid and modification faults before any device side effect. Multiple matches currently prefer the first without setting TS. |
| Cache | `cache.rs:2–32,112–124,193–227` has 512 lines in each cache, virtual index, physical tag, write-back and explicit maintenance. | Keep 32-byte I and 16-byte D lines per NEC, even though M 2606–2608 requests a larger D cache. Test conflicts 8 KiB apart, dirty eviction, stale I after a program upload and explicit invalidation. Check LL/SC under DMA separately from cache maintenance. |
| Timer and pins | `cp0.rs:425–459,495–528`, `step.rs:400–449,484–514`. Half-cycle phase and wrap are retained. External pins 0–4 are IP2–IP6. | Feed SYS through `set_line(0, ...)`. Check Count equality during a fetch wait, IP7 cleared only by Compare write, IP2 surviving it and pending IRQ recognition before the next fetch. Do not advance CP0 a second time in the scheduler. |
| Bus and DMA | `bus.rs:15–88,116–151`, `step.rs:77–112,327–343,400–449`. `Access::beats` accounts for 32-bit words. `Cpu::part` issues at most one request. | Provide a full physical `Bus` with widths 1/2/4/8 for reads and 1–8 for stores. Charge wait clocks including chip-select and arbitration. System DMA, V53 DMA and display fetch are board competitors. Console RDRAM costs and MI interrupt numbering stay local to N64. |

**The timing limit matters.** A request reaches the bus before
`Bus::clocks` is queried. The default line access transfers whole
doublewords synchronously. An I fill is eight SysAD beats, a D fill
or eviction four. A wait can separate eviction from fill. It cannot
by itself represent a device observing the middle of either transfer,
or a read whose result becomes available only at a later grant. There
is also no bus-fault result in the current trait.

1. For uncontended diagnostics, implement transactions at the request
   boundary with masks and a recorded cost. Never split one read-clear
   register into several independent side effects. Prove alignment and
   lane behavior with a recording bus.
2. Before claiming contested timing, establish the visibility point per
   target (U-6391). If responses can be deferred or interleaved, extend
   the shared chip with request, grant and completion phases. Save owner,
   next beat, pending payload, error and remaining wait. Apply the read
   or write side effect once at grant. Keep the existing synchronous
   adapter for N64 and prove equivalence when no master intervenes.
3. Build on `top-vr4300/tests/parts.rs:80–177`. Charge each
   `Part::Wait` once, then only the residual `Step::Done` clocks
   or `EXCEPTION_CLOCKS` at exception entry. Replay from cuts between
   all parts. Run existing N64 CPU, machine and identity tests alongside
   the new tests whenever the shared interface changes. Keep U-5101
   through U-5107 with the original CPU work. HNG64 wait states need
   their own measurements.

## 3. Arcade audit and integration

### Set assembly

`top-arcade/src/driver.rs:7–42,81–154` and
`romset.rs:17–96,117–145,243–288,293–497` already provide
`DriverInfo`, `GameDef`, auxiliary sets, dependency resolution, erased
regions and exact signature checking. Append `BoardId::Hng64` at
implementation time and declare `romset/hng64.rs`. Register in
`top-machine-arcade/src/drivers/mod.rs:13–104,123–157`. Keep the
firmware container `hng64` auxiliary. Use normal Arcade lookup, outside
the MVS delegation. No disk or sample pack is required.

| Region | Recipe proposal and acceptance vector |
|---|---|
| Program | Add a generic swapped 16-bit group on 32-bit stride. Current `Word16Swap` is contiguous and `Group` cannot reverse. Use base offsets 0 and 2 as distinct slots. For synthetic sources A0 A1 A2 A3 and B0 B1 B2 B3 expect A1 A0 B1 B0 A3 A2 B3 B2. Reject odd length and overflow. Test inherited replacement and continuation. |
| Scroll and sprites | `Byte16Low/High` at a common base and `Byte32(0..3)` respectively. Keep the raw assembled bytes canonical. Derive the paired-half scroll view on fetch. Test a half-populated final bank. |
| Vertex | `Group { width: 2, skip: 4 }` at base, base+2, base+4. Read little-endian lanes at six-byte strides. Test group and bank boundaries. |
| Texture and sample | `Raw` with explicit erased holes. Keep four texture region identities, permit immutable backing reuse after digest comparison. Exercise a synthetic asymmetric population to catch accidental aliasing. |
| Firmware and defaults | Distinct `RegionId::Other` values for boot, link flash, FPGA configuration, MCU and interface seed. Reserve `NvramDefault` for the separate 16 KiB seed where present. Keep the MCU's full 32 KiB. No standalone V53 program ROM. |

**Selection gap.** The resolver visits parent, BIOS and device sets.
A dependent replaces inherited chains by region, offset and lane. It
keeps multiple local loads at the same slot. Stacking the four BIOS
alternatives or the three EEPROM seeds together would require unrelated
files and overwrite selected data. Start with one explicit combination.
Then resolve exactly one BIOS, kit seed and matching optional factory
population before signature collection. Retain the real container name
and propagate the chosen layout through discovery, audit, content roles
and launch. Verify `LoadedRegions::assembled_from` and dimensions.
Use `archive_parent` for lookup-only relationships, `parent` for actual
inheritance and `arcade_set` for a selected clone.

**Host checks.** `top-content/src/arcade/mod.rs:33,81–117,128–176,276–309,437–522`
and `top-runtime/src/family/arcade.rs:141–211,335–405`. Exercise ZIP,
7z and folders, merged, split and non-merged sets, renamed members,
sibling BIOS and configured firmware directories. One shared firmware
hash cannot identify a game. Require length, CRC32 and SHA-1. Retain
bad-dump diagnostics and erased optional or undumped holes. Distinguish
an inventory match from a bootable combination. The largest proposed
region envelope from §3 of the study is 264 MiB before firmware
(32 + 64 + 64 + 64 + 24 + 16). Measure audit and launch peak memory
against the 512 MiB input limit, including duplicate signatures and
sparse regions. Keep immutable bytes out of rewind slots.

### Panels and storage

- `top-arcade/src/cabinet.rs:7–120` has four active-high player masks,
  six actions per player, four coin lines, two service contacts and
  byte-sized DIP banks. Apply polarity at the wiring boundary. Test
  P2 action four, simultaneous directions, service and coin edges.
  Keep a Buriki-style binding preset outside guest behavior. Expose
  only switches with an established use.
- Follow `top-machine-arcade/src/run.rs:220–246` for typed input at a
  published cut. Model 1's axes alone omit shifter, view, music and
  calibration. Carry three aim pairs, triggers, pump, bomb and the
  third service contact in a shooting panel. Reject incompatible
  panels. Record input samples before ADC completion. Publish lamps,
  meters, motor and recoil transitions on retained execution only.
- `top-arcade/src/nvram.rs:4–18`, `top-session/src/arcade/mod.rs:49–59,142–161,282–306`
  and `top-runtime/src/family/arcade.rs:40–65,426–480` show generic
  256-byte battery and 128-byte EEPROM slots and a primary save path.
  Add a 16,384-byte battery declaration and a distinct 256-byte BR9020F
  kind. The [93C46](../../../crates/top-eeprom-93c46/src/lib.rs#L1-L28)
  has half the capacity. Verify protocol before sharing serial logic.
  Add RTC seed and subsecond state. Only add writable flash overlays
  for verified programming paths.
- Extend the CPS-3 multi-device pattern under
  [ADR-0070](../../adr/0070-save-media.md). Bind cabinet and interface
  saves to explicit identities, isolated per set by default. Apply
  verified defaults once to empty slots. Reject incompatible lengths
  without overwriting user data. Exercise reset, power loss during a
  serial write, restored dirty state and independent retained commits.

## 4. Scheduling, state and output

**Time.** `top-time/src/arcade.rs:7–50` provides the rational driver
grid. Propose a 2.4 GHz integer tick rate for initial experiments.
At a rounded 100 MHz pipeline this is 24 ticks per CPU cycle and 72
per external cycle. A 32 MHz oscillator uses 75 ticks, 16 MHz uses
150, 8 MHz uses 300 and 10 MHz uses 240. Treat the rounding as a
test configuration. For the reported 33.333 MHz input, 50.113 MHz
video source, DSP, RTC and non-integral ratios, carry exact rational
remainders from power-on. Compare sub-tick deadlines by cross products
before assigning a tie. Use checked wide intermediates and reject an
unrepresentable cut without mutation.

Use the exclusive target in `top-machine-arcade/src/run.rs:247–258`.
Keep events at the cut pending. Proposed tie order for tests is input
edges, due bus completions, device latches including beam and audio,
IRQ collection, then new requests. Serialize outstanding grants. Test
ties with reversed producers and revise ordering by evidence. Do not
import the comparison model's host spins, fourfold link clock or
constant list latency. Keep the beam, Count, sound and link timers
running while another device waits. No wall-clock input, thread race
or random initial RAM.

**Output.** `top-arcade/src/driver.rs:44–78`, `video.rs:16–32`,
`top-machine-arcade/src/drivers/mod.rs:107–121` and
`top-session/src/arcade/mod.rs:161–180,308–329,427–456` assume a
launch-time cadence and at most variable active width. Add a driver
field-completion counter and re-evaluable deadline with the current
fixed-rate default for existing cabinets. Stop at a completed field
even if blank. Preserve aperture, parity, line history and dot periods
through [ADR-0063](../../adr/0063-video-frame-contract-views-interlace-rasters.md).
Check raw DSP buses before cabinet mixing and deterministic conversion
to 48 kHz stereo. Save resampler phase and filter history. Use the
emitted frame count for `PcmBatch.first`, including cuts on a sample.

**Identity.** Extend `top-machine-arcade/src/state.rs:47–129,210–298,352–452`
with configuration, active driver codec, validation, memory blocks and
instance description. Keep `ARCD` and `ARC0` at the established machine
and header positions. Place the board at path [1,0,0,0] and chips on
higher paths with unique tags. Bind board epoch, clock inputs, PRId,
kit, wiring, switches, link ID and topology, resources, continuation
versions, result-affecting profile and assembled digest. Live battery
bytes belong to state. Keep inactive boards out of the positional codec.

The VR4300 already uses `N6CP` version 1 (`step.rs:70–72` and
`schemas/n64.lock:2–4`). Preserve that historical entry. Establish
shared ownership of that same layout in `schemas/shared.lock` with the
schema validators before adding a second consumer. Verify tag uniqueness
and both families' witnesses. Append new shared chip versions there
and board layouts to `schemas/arcade.lock`. Bump the relevant chunk
or behavior epoch when a contract changes. Refresh
`top-systems/tests/standalone_ids/arcade.rs` and the N64 witness if
affected. No renumbering of published identities.

Save CPU continuations, caches, TLB, IRQ and transfer phases, pending
packet words, previous primitive, color and depth, partial lines,
sprite winners, voice history, DMA, GPIO counters, serial shift state,
ADC progress, mailbox flags, RTC and link traffic. Reconstruct only
proved derived data. Validate lengths, clock residues, queue bounds and
kit identity before committing a restore. Exercise save and load one
tick before, at and after observable edges. Check a single long run
against many short cuts and replay, comparing every saved byte,
event, memory digest, native pixel and audio frame.

## 5. Milestones

Each row is a proposed independently reviewable result. Continue with
provisional behavior where evidence supports it. Record every divergence
against the source confidence in the [study](README.md#references).

| Stage | Needs | Work and exit test |
|---|---|---|
| A. Inventory | — | Synthetic DG1 and DG2 sockets through Arcade. All six region classes round-trip across container forms. A corrupt lane, missing MCU or mismatched seed produces the expected typed diagnostic. |
| B. Reset and bus | A | VR4300 strap, full map, SRAM, RTC, IRQ and DMA. Run the opening demonstration with an instrumented tile fetch. Prove N64 reset and state regression tests. U-6390–6395. |
| C. Cabinet | B | Implement TLCS-870 by package, serial BR9020F, exchange arbitration, ADC and digital panel. Run a synthetic program that reads the seed, receives a command and returns a report. Verify wrong-kit response under external firmware. U-6430–6433. |
| D. Link and boot | B, C | Link flash, Kawasaki peripherals, ARCNET registers and mailbox timing. Verify isolated RAM test, timeout and reply IRQ. Observe BIOS POST milestones on a local verified set, without readiness injection. U-6440. |
| E. 2D and scan | B | Background, palette, raster, sprite sort and clears. Render a checker grid, split floor, chain and blank-to-active transition. Show service text and verify inputs with C/D. U-6410–6412. |
| F. 3D and mix | E | Submit successive camera, projection, transform and compact placement lists. Validate clipping, packed textures, light, transparent depth, page readback, mixed priorities and fades with pixel probes. U-6400–6403, U-6413. |
| G. Sound CPU | B | Qualify V33A-specific instructions, timer and DMA independently. Boot uploaded synthetic code from the last page, remap a low page, acknowledge IRQ5 and return a reply while IRQ2 is pending. U-6420. |
| H. Sound output | G | L7A1045 selection, register readback, loops, filtering, independent sends and DMA channel 3. Compare impulses, 32 simultaneous voices and a cursor collision before and after restore. U-6421–6423. |
| I. Cabinet qualification | D, E, F, H | Verify the four fighters, region and kit cross-tests, both driving panels and all three gun stations. Log service, attract, coin/start, play, reset and save persistence separately. Add deterministic paired-cabinet link and disconnect tests. U-6434–6435, U-6440. |
| J. Performance | Qualified model per subsystem | Measure CPU time, memory, readback and replay costs for menu, busy geometry, line effects and dense PCM. Qualify changes individually under §6. |

**CPU prerequisites for C and G.** `top-tlcs900/src/lib.rs:2–20`
describes the different TLCS-900/H architecture. `top-v30mz/src/lib.rs:2–22`
describes a WonderSwan core missing V20/V30 extensions. Neither is
a drop-in substitute. `top-x86/src/lib.rs:2–22` shares ModR/M and
flag arithmetic only. Verify V53A-specific opcodes, flag exceptions,
prefetch, extended addressing, peripheral relocation and interrupt
acknowledge from device documentation and synthetic traces before
claiming coverage. Compare the DMA unit against
`top-upd71071/src/lib.rs:2–32`, interrupt acknowledge against
`top-i8259/src/lib.rs:2–14` and asynchronous transfers against
`top-i8251/src/lib.rs:2–18`. The counters in `top-i8253/src/lib.rs:2–18`
need a specific 8254 subset audit. Test timer latching and read-back,
DMA mode selection and byte versus word port spacing before extracting
pure logic or composing existing peripheral chips in the family.

**Verification discipline.** CI runs authored programs, patterned
sockets, bus and pixel probes without media. Label comparison-only
expectations `single-source`. For owner runs record only hashes,
configuration, input sequence, event times, first divergent operation
and result digests. Report missing-media tests as skipped. Keep game
content, firmware, raw traces containing media and dumps out of the
repository, issues and PRs. Add side-effect-free inspection of physical
addresses, DMA grants, packet index, layer winners, IRQ masks, MCU
serial phase and voice positions through
`top-host-api/src/debug/family/arcade.rs` when registered. Keep product
strings in `locales/<lang>/arcade.ftl`.

## 6. Exact first, then acceleration

[Vision](../../VISION.md), [fast paths](../../process/FAST-PATHS.md),
[ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md)
and [ADR-0068](../../adr/0068-rendering-numbers-threads-and-gpu.md)
govern the proposal. Offer Exact alone at first. Run the guest code
and maintain event-visible software color, depth and mixer state.
Use integer arithmetic for fixed-point operations, explicit rounding
and `top-softfloat` for provisional floating arithmetic. HNG64 has
no host-float exemption. No game-specific waits, ID overrides, native
firmware service or fixed network success. A workaround for missing
knowledge requires a [hack record](../../process/HACKS.md).

1. **CPU and bus.** Evaluate decoded block reuse and direct cache hits
   only after interpreter parity. Guard on translation, permissions,
   instruction bytes, exceptions, observer needs and interrupt horizon.
   End batching at the first possible conflicting grant, poll, scan
   latch, reset or cut. Force each guard to fail in tests.
2. **Software jobs.** First isolate a chip-level video codec if jobs
   become useful. Freeze only inputs known to remain stable, including
   packet state, relevant texture and palette versions, initial color,
   depth and ordering. Parallelize disjoint regions only after proving
   independence. Keep writes in guest order within a region. A caller
   supplies workers. Fall back to serial execution on overlapping
   readback, unresolved visibility, line writes or missing executor.
   Join before any CPU read, DMA, scanout, IRQ, observation or save
   that can distinguish the result.
3. **GPU shadow.** Follow ADR-0068 §6. Feed versioned frozen job bytes
   through the neutral carrier to a proposed host `top-render-arcade`
   adapter using the chip codec and `top-gpu`. No dependency on either
   family from the renderer. Use integer compute for coverage, Z,
   interpolation and blend. Keep software authoritative. Compare all
   written bytes, untouched guards, timing and state at every merge,
   including equal-depth and alpha cases. Drop any mismatched result.
4. **Optional authority.** Require the full cross-device capture gate,
   per-device startup self-test, deterministic sampling and revert on
   faults per ADR-0068 §6.4 and [ADR-0071 §6](../../adr/0071-large-states.md).
   Budget the mirror and three replay anchors from rewind history.
   Keep the option off by default, unavailable under disallowed claims
   or insufficient budget. Require a measured gain including readback.
   Device loss falls back to software, and a mismatch triggers replay.
5. Every shortcut documents its model, equivalence condition, off
   switch and differential test. Play allows proved paths and explicitly
   accepted decisions. Fast may include disclosed approximations.
   Never reduce guest time. Bind result-changing choices to identity,
   with cold boot for incompatible profiles. Exclude proved caches,
   worker count and GPU device from state. A title cannot supply a
   result or override a failed guard.
