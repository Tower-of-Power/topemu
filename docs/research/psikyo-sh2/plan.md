<!-- SPDX-License-Identifier: MPL-2.0 -->
# Psikyo SH-2 implementation plan

2027-01-01 · Proposal for [#5275](https://github.com/Tower-of-Power/topemu/issues/5275) · [Hardware and set matrix](README.md) · [ADR-0075](../../adr/0075-arcade-family.md)

**First game — Strikers 1945 II (`s1945ii`).** The 1 MiB program pair,
contiguous 32 MiB graphics, full sample device and known 256-byte seed
were verified locally. There is no auxiliary data socket to debug. Two
buttons and one screen suffice. Its service and late-stage row effects
make better early checks than a static title screen. Require a synthetic
diagnostic first. Follow with Gunbird 2 to exercise the relocated ports
and data ROM, then TGM2 to expose fractional timing. Start PS4 with
`hotdebut` for two heads, four answer panels and one 4 MiB sound ROM
[hardware §§1, 3, 5–7](README.md).

## 1. Decisions

| Decision | Reason |
|---|---|
| One `psikyo_sh2` Arcade driver with immutable board, raster, harness and population profiles | PS3-V1, PS5 and V2 share a video device. PS4 changes the video and banking, while the CPU, serial and sound interfaces stay close. Keep a distinct PS6807 module and state variant |
| New family crate `crates/top-arcade-psikyo-sh2` | Own board scheduling, bus, both video devices, physical inputs, ROM views and output wiring here. Keep game names and container choices in the assembly |
| New chip crate `crates/top-ymf278b` | The synth has its own clocks, sample bus, pins and reusable state. Keep a separately testable OPL3-compatible FM module inside it. A chip cannot depend on another chip. Extract pure arithmetic into a library if another implementation needs it |
| Extend the shared serial implementation with a separate 93C56 ×8 profile | Existing Microwire pins and timed commits are useful. A fixed-size 93C46 state cannot represent the larger device. Preserve existing wire identities |
| Keep seven CPU-local ticks per clock and map them to absolute board deadlines | The folded CPU already uses this scale. A timer or IRQ can land inside a field. Do not lose fractional cycles when the frame rate changes |
| Deliver one packed PS4 image to Arcade, with separate internal scanouts | A single window, one input timeline and one audio stream already fit the host. A view change must leave both heads running |
| Start all execution presets on the same board model | Any accelerator must meet [FAST-PATHS](../../process/FAST-PATHS.md). No game-specific waits, CPU patches, fabricated EEPROM success or PC skips |
| Catalogue both conversions separately and gate playable status on evidence | BM1045 has substitute media. Both have uncertain CPU/video/sound equivalence and fail a debugger-sensitive comparison [U-6531](../../unknowns/U-6531-psikyo-conversions.md) |

Use [CONTRIBUTING](../../../CONTRIBUTING.md) layer metadata and automatic
workspace membership. Record path dependencies in the lockfile. The new
family depends on foundation, chips and audio. It takes board-local
configuration and memory slices. It cannot depend on sibling family
`top-arcade` or the kernel. Use the existing machine to translate.
Before implementation, put each hardware contract in its owning module
header with numbered quirks, unknowns, source lines and confidence. Require
an ADR for changes to shared contracts and register any workaround under
[HACKS](../../process/HACKS.md). The entries below propose no workarounds.

## 2. Reuse audit

Repository paths are relative to `crates/` at
`9b371547356a4de3d4d42d10c105a4524acd1b96`. These are code observations
and proposed changes. Hardware confidence and external citations are in the
[study](README.md#references).

| Existing seam | Reuse | Missing work |
|---|---|---|
| `top-sh7604/src/lib.rs:2–45,61–111`, `master.rs:42–110,895–945,2515–2542` | One `Sh7604`, `Config`, reset vectors, `Inputs`, `ProcessorTime`, `skip_to` and `run` as used by 32X/Saturn and CPS-3 | Supply board pin levels, change times, mode assumptions, bus completion and remapped IRQ levels. No cartridge fetch transformation on originals |
| `top-sh7604/src/cache.rs:8–32`, `dma.rs:4–30`, `peripherals.rs:12–34,197–210`, `master.rs:1170–1367,1519–1569` | 4 KiB cache, arrays, purge and aliases, two DMAC channels, INTC, DIVU, FRT, WDT, BSC/refresh, SCI and UBC | Honor programmed devices even during idle, including CPU/DMA non-coherence. Characterize which ports the titles actually touch. No demonstrated external SCI peer, FRT capture, DREQ source, break or WDT feedback |
| `top-arcade-cps3/src/bus.rs:212–326,332–385`, `state.rs:22–56`, `lib.rs:172–177` | Example of `Bus<ProcessorTime>`, outstanding grants, strobes, watchdog service, `run_dma_at` and CPU limits | Build Psikyo decode and ownership. CPS-3 disables fast paths and installs a fetch mask. Its waits, video DMA priorities and flash protocol are board-specific |
| `top-sh7604/src/master.rs:1041–1167,1396–1492,2130,2363`, `play.rs:1–55`, `Cargo.toml:18–31` | Decode reuse, private instruction prefix, guarded folds and peripheral calendars. `set_fast_paths(false)` provides a control | The private prefix can certify as little as one queued register instruction. Cartridge `PlayPort` has MD retry semantics. No ready SH7604 `top-block` executor or dependency. Qualify any new path on this bus |
| `top-block/src/lib.rs:2–25`, [ADR-0095](../../adr/0095-foundation-b-block-execution-and-lockstep.md) | Block keys, execution budgets, page epochs, fallback and lockstep tools | If profiling warrants blocks, add an SH-2 implementation with delay slots, cache/array writes, CPU and DMA code changes, observer exits and deadline proofs |
| `top-eeprom-93c46/src/lib.rs:5–48,73–101,188–221,244–339`, `top-cart/src/microwire.rs:28–38,56–78` | Reuse the first crate's `drive`, `data_out`, `advance`, `busy_until` contract and command engine | 128 bytes and 7/6 address clocks in the first. Jaguar 93C56 is 128 × 16 with eight clocks. Introduce 256 × 8 with nine shifted bits, eight cell bits and a new state tag. Audit shifter widths and special commands |
| `top-arcade/src/driver.rs:9–135`, `video.rs:5–32`, `nvram.rs:4–18` | `BoardId`, `GameDef`, `DriverInfo`, `DriverRegistry`, `ScreenSpec`, `NvramDecl` | Append next stable board ID and key, profile-specific driver rows, `Eeprom93c56`, geometry, refresh, epochs and DIP declarations. Keep one Arcade family |
| `top-arcade/src/romset.rs:20–98,120–135,197–208,325–365,387–548` | Parent resolution, `Signature`, `MemberSource`, `Layout`, `assemble_regions`, region digest and `LoadedRegions` | Add `romset/psikyo_sh2.rs`, swapped halfword lanes and explicit ignored input tails as described below |
| `top-machine-arcade/src/drivers/mod.rs:4–28,113–169,176–338`, `drivers/cps3.rs:130–185,219–252`, `run.rs:32–56,95–158,265–282,369–392` | Closed `ArcadeMachine`, `REGISTRY`, `Sink`, `Arcade::from_game_with_saves`, `ArcadeExt` | Add `drivers/psikyo_sh2.rs`, register games, construct the physical board, wire every dispatch arm including reset, tick, kept bytes, RGB recovery, input and advance |
| `top-machine-arcade/src/state.rs:27–109,233–288,385–556,589–719` | `DriverConfig`, `Parameters`, `Scalars`, active-driver visitors, preflight and memory blocks | Bind profile, CPU revision and normalized media. Add scalar wire layout, attachment validation, instance descriptors and cut validation |
| `top-runtime/src/family/arcade.rs:98–164,173–237,296,419–434,489–548` | Merged/split resolution, `arcade_set`, scan and exact-size primary save attachment | Refuse incomplete profiles, advertise panel devices and pass 256-byte primary saves. The generic boot path passes the first attachment through `KeptMemory.battery` even for EEPROM |
| `top-session/src/arcade/mod.rs:41–68,186–230,293–301,403–425,453–495,499–543,623–641,781–837`, `devices.rs:6–40,88–123` | `cabinet_save`, `ArcadeSession`, options, `PortSet`, `HostEventKind::Device`, output batches | Recognize the new EEPROM kind, four players, active harness, settings, portrait aspect and paired aspect. Currently only System 32 varies the two-player default and the execution report is Exact |
| `top-runtime/src/movie.rs:86–129`, `driver.rs:613–614,1132–1143,1186–1189` | `seat_manifest`, replay law, execution identity, console rows, media/options digests and recorded host events | Prove complete boot identity and device bit round trips. Cover panel reads, held contacts, reset and save-backed starts. Refuse mismatched playback before mutation |

### Media and save boundary

1. Use `MainCpu`, `Graphics`, `Samples`, `NvramDefault` and a separate
   logic region when required. Match length, SHA-1 and CRC32, then scatter.
   `Group` with width 2 and skip 2 handles unswapped graphics lanes.
   `Word16Swap` writes contiguously. Neither alone can swap within each
   grouped program word and skip the other half. Add one explicit load
   operation with an even-length check and offsets 0 or 2. Keep the existing
   clone replacement key (region, offset, lane).
2. Use `Reload` on each repeated Integral lane. Add a source-only skip for
   BM1045 that advances the verified member length without a destination
   write. Reuse `archive_parent` for a revised complete recipe that must
   search a merged parent without inheriting incompatible loads. Preserve
   `BAD_DUMP` status. Never identify a bootleg by the common graphics.
3. Validate `LoadedRegions::assembled_from` against the resolved recipe
   before launch (`top-arcade/src/romset.rs:270–277`). Keep SHA-256
   region identity stable across directory, split, merged
   and renamed archives. Only the recipe swaps EEPROM pairs. A valid
   256-byte user save takes precedence over the complete seed. Otherwise
   cold-start from the seed or the declared blank comparison profile.
   Reject or detach an invalid save by the existing host rule. Never save
   partial writes, regenerate the seed on reset or write into an archive.
4. Use the `EEPROM` save ID for this primary memory and verify its content
   namespace across clones. Round-trip through the same primary memory
   getter (`ArcadeMachine::nvram`), save declaration, restore and dirty
   callbacks. Leave the secondary `eeprom()` empty to avoid attaching
   the same part twice (`drivers/mod.rs:226–248`, session lines 180–191). `cabinet_save`
   currently tests specifically for `Eeprom93c46`. Changing just the
   declared length would send the new save to the wrong slot.

## 3. Scheduling and state

Use an integer grid of **200,454,450 ticks/s** for the nominal 57,272,700
Hz board. Seven ticks advance the SH-2 and Yamaha by one input clock.
For a 57,272,727 Hz crystal, preserve its exact half rate on a grid
of 400,909,089 ticks/s with 14 board ticks per clock. Translate
`ProcessorTime` explicitly. The session takes the numerator as its clock
[session:215,240–251](../../../crates/top-session/src/arcade/mod.rs).
Bind the selected ratio and conversion to the profile. For TGM use
57,272,727 / (8 × 443 × 262) Hz. The ordinary 60 Hz profile remains
provisional [U-6500](../../unknowns/U-6500-psikyo-raster.md).

* Advance to the earliest pending strobe, line or blank edge, timer,
  header completion, audio sample, EEPROM commit, reset, internal deadline
  or caller cut. Round absolute edges using `DriverInfo::next_frame`.
  Preserve residue in both directions. The full model must stop inside a
  field, even when the host only requests whole frames.
* Until U-6501–6504 are settled, use this tie order in synthetic tests.
  Finish granted bus beats once, settle due chip and display events,
  recompute level pins, then admit DMA and CPU work. Trace ties separately.
  Retrying a posted transaction cannot read a serial pin or increment a
  wave address twice. A masked IRQ stays pending at its source.
* Keep six native Yamaha outputs until board mixing. Resample
  deterministically to the Arcade 48 kHz sink
  (`top-machine-arcade/src/drivers/test_board.rs:39`). Save interpolation
  history and sample phase. A discarded host batch still advances all
  timers, slots and IRQs. Define the first sample edge explicitly in
  the session batch calculation, including a cut exactly on that edge.
* Under `ARCD`, keep `ARC0` at path 0. Assign fresh board and video tags
  and separate instance paths for board, SH-2, video, YMF278B and EEPROM.
  Save CPU continuation and cache, bus grants, pending levels, clocks,
  live and captured object data, registers, scan position, both partially
  drawn heads, all RAM, mixer, bank selectors, input contacts, serial
  shifter and busy operation. Derived decode and host-view caches rebuild.
* Validate sizes, phase bounds, pending ownership and mounted profile
  before changing state. Keep mutable settings out of the media digest.
  Bind the initial save to replay through the movie start state. Version
  changed chunks or board epoch, append `schemas/arcade.lock` and
  `schemas/shared.lock`, and refresh
  `crates/top-systems/tests/standalone_ids/arcade.rs` with each addition.
  Save after a partial command and during a two-screen update. Compare
  event order, image, PCM and state digests after reload and rewind.

## 4. Sound scope and cabinet presentation

**OPL4 is a separate workstream.** A search of Rust sources and crate
manifests for YMF278, YMF262, OPL4 and OPL3 found no model. YM2413 is
OPLL (`top-ym2413/src/lib.rs:2–6`). YM2151 is OPM
(`top-ym2151/src/lib.rs:2–9`). Neither has this
register or slot interface. Estimate two large synthesis tickets, two
medium interface and integration tickets and a medium independent
qualification ticket. The chip can also serve MSX MoonSound (including
its ROM/RAM mapping) and Metro hardware such as Bal Cube and Mouse
Shooter GoGo [MAME 0.289, `src/devices/bus/msx/cart/moonsound.cpp:51–87`,
`src/mame/metro/metro.cpp:45–49,447–454`, single-source]. Keep external
storage and clock selection with the consuming board. A future stand-alone
YMF262 needs its own dividers and mode tests.

**One window.** `DriverInfo` has one screen and `Sink::frame` carries
one packed raster. Use a logical 640 × 224 or 640 × 240 PS4 canvas,
two 320-pixel views side by side, displayed at 8:3. Apply each head’s brightness
to colours from the shared palette. Add left-only and right-only views at 4:3 using a
320-pixel crop with full pitch. Clock both outputs and mix both audio
channels in all views. Keep per-head pixel timing on the board. The
composite width does not double the physical dot clock.

Linked Game Gear already crops a composite while preserving pitch, with
a dimension-specific guard (`apps/top-app/src/presenter.rs:51–67`).
Virtual Boy can double its display width for side-by-side presentation
(`top-session/src/vb/present.rs:58,427`). Use the same presentation
principle and explicit cabinet metadata. Avoid triggering a crop simply
because an unrelated frame happens to be 640 pixels wide. Include
screenshots, rewind and a restored first frame in host verification.

**Vertical.** MAME ROT270 means 90° counterclockwise
(`src/emu/emucore.h:169–178`, 0.289). TopEmu rotations are
counterclockwise. Use `ScreenOrientation::Rot90` with 320 × 224 scan
order, 224 × 320 output and 3:4 aspect. Check that the source top left
moves to the bottom left on both live and restored paths
(`top-session/src/set_output.rs:15–30,54–92`). Keep logical stick
directions in cabinet coordinates. Apply guest flips before presentation.

**Contacts.** Four joystick players fit `CabinetInput`. Its player mask
is 11 bits (`top-arcade/src/cabinet.rs:7–57`). A Mahjong panel needs
19 tile/action keys plus Start. Define a panel device with named action
bits in `DeviceInput.actions` and retain Start on the cabinet console.
Route panel events before the current u16 conversion. Follow the
System 32 panel path for additional held state, expose it to device
readback, and record the logical actions. PS4 multiplexing and G-Taste
encoding belong to the board. Choose the harness at boot. Enforce
four-way TGM input deterministically and test conflicting directions.
Use `locales/<lang>/arcade.ftl` for family labels.

## 5. Work order

Each row is one proposed ticket. S is a bounded change, M spans a device
or integration surface, L needs a subsystem and its own oracle. The
dependency column lists prerequisites. Rows with their prerequisites
met can proceed in parallel. The lane names identify shared files that
should land in sequence. All tests below are future acceptance criteria.

| ID | Lane and deliverable | Size | Needs | Testable exit |
|---|---|---|---|---|
| 01 | Contracts. Freeze profile schema, bus events, traces, device ownership and ADR scope | S | — | A synthetic fixture names every field, clock conversion and signal owner. Reject an incompatible video and harness combination |
| 02 | Media. Add halfword swap with stride and ignored tails | M | 01 | Alternating labelled lanes, reloads, parent overrides and ignored bytes yield exact expected regions. Reject odd lengths, overflow and tampered tails |
| 03 | Serial. Add 93C56 ×8 and shared state | M | 01 | Shift both top-bit values, cells 00/FF, enable/disable, all commands, abort and timed completion. Restore mid-bit and mid-busy. Old 93C46 witnesses stay unchanged |
| 04 | Board. SH7604 bus, memory, pin scheduler and diagnostic ROM | L | 01 | Synthetic reset enters ROM, runs cached and uncached RAM code, services both levels, exercises a timer and DMA, and resumes a posted split transfer exactly once |
| 05 | Audio. Shared YMF278B ports, modes, deadlines and timers | M | 01 | Log first and subsequent status, masks, simultaneous overflow, IRQ release and reload clocks with output disabled. Save on the preceding edge |
| 06 | FM. OPL3-compatible operators, modulation, rhythm and buses | L | 05 | Synthetic key/release, feedback, four-operator and rhythm traces match independent channel and routing vectors before board mixing |
| 07 | Wave. External bus, header loads, all 24 slots, envelopes and LFO | L | 05 | Synthetic 8/12/16-bit ramps cross loops and 1 MiB boundaries. Assert odd sample, header 383/384, memory readback, damp and key retrigger |
| 08 | Audio. Combine clocks, output pins and board routes | M | 06, 07 | Exactly 192 FM updates per 171 native samples. Isolate each pin, test mono and two-head routing and compare one long run with uneven cuts |
| 09 | Audio. Independent chip qualification | M | 08 | Compare timer edges, bus reads and unmixed synthetic channel captures. Log each mismatch under U-6520–6522 and label comparison-only vectors |
| 10 | Media. Declare the 24 sets and profile selectors | M | 02 | All names resolve to the §6 matrix. Split and merged synthetic clones agree. Detect a missing seed, wrong parent, mirrored lane and borrowed parts |
| 11 | Video A. PS6406B RAM, register lanes, objects and scale | L | 01 | Bound unterminated lists. Check last-entry draw, sign extension, both depths, flips, clipped 2 × 2 tile object, unity and fractional steps |
| 12 | Video B. Tile banks, line parameters and colour effects | L | 01 | Switch scroll, scale, priority, alpha and bank on consecutive lines. Verify map wrap, tall bank transition, zero pen, BF/C0/FF and fill/overlay extremes |
| 13 | Video A. Compose PS6406B and connect raster timing | L | 04, 11, 12 | Cross both priority fields with reversed list order. Check tied overlay and row swaps. Writes either side of the comparison blank produce the predicted distinct fields |
| 14 | Arcade. Register the diagnostic, settings, state, host input and movie path | L | 03, 04, 08, 10, 13 | Headless synthetic boot produces picture, PCM and serial writes. Restore mid-DMA, reload a save, rewind and replay the same inputs to equal hashes. Reject wrong board, seed, DIP and epoch |
| 15 | PS3-V1. First commercial comparison and portrait output | M | 09, 14 | With verified s1945ii reach service, attract, coin, start and play. Compare row effects and sound IRQs. Confirm top-left marker, aspect and held inputs across reload |
| 16 | PS3-V1. Remaining five sets | M | 15 | Verify Sol Divide graphics byte order and Korean region, Daraku auxiliary data, four buttons and flash, both Space Bomber revisions and settings isolation |
| 17 | PS5. New decode and international jumpers | M | 15 | Exercise relocated I/O and data reads on both Gunbird sets and Strikers III. Compare A/B labels, voice differences and ROM checks with disposable saves |
| 18 | PS5V2. Sparse banks, operator settings and high refresh | M | 17 | Dragon Blaze and Gunbarich read the expected populated pages. For both TGM revisions verify 464,264 clocks per comparison field, four-way input, no long-run drift and separate saves |
| 19 | Controls. Mahjong actions, harness option, encoder and multiplexers | M | 03, 04 | Round-trip every key and Start through device state. Assert no-row, multiple-row and two-player returns. Separate joystick from encoded G-Taste contacts |
| 20 | PS5V2. G-Taste integration | M | 18, 19 | Verify swapped factory seed, persistent settings, both harnesses, recorded panel actions and correct sparse graphics pages |
| 21 | PS4 video. PS6807 list, shared graphics, independent scanouts | L | 01 | Synthetic objects share a tile and colour across both heads. Verify destination, skip/end, order, independent flip, clear and gain at both heights |
| 22 | PS4 board. Decode, interrupt, four bank selectors and four players | M | 04, 08, 21 | Exactly one level-4 request per paired field. Compare all nibble lanes, masked byte writes, active voice bank changes and both sets of controls |
| 23 | PS4 host. Composite, head selection, restoration and Hot Debut | M | 14, 22 | Verify answer and credit routing for P1–P4, first-frame restore, view changes and paired-frame hashes. Cropping leaves both board and PCM hashes invariant |
| 24 | PS4 sets. Mahjong games and Lode Runner revisions | L | 19, 23 | Run both panels, Integral mirrors and 4 Ever page checks. Record A/B sample diagnostics independently. Report missing media and unresolved checks explicitly |
| 25 | Conversions. BM1045 and SK000420 evidence and profiles | L | 17 | Match verified chip inventory, program/data overlap, zoom addresses and test RAM. Compare list visibility with observation enabled and disabled. Keep unresolved boards unavailable with precise reasons |
| 26 | Performance. Balanced cost census and correctness controls | M | 15, 17, 18, 23 | Record per-board profiles and worst fields as below. Flag any missed deadline. Repeat on remaining profiles as 16, 20, 24 and 25 land |
| 27 | Qualification. Complete the compatibility and replay matrix | M | 16, 20, 24, 25, 26 | Each set has a hash-qualified result or a specific missing prerequisite. Repeat cold/warm, save, movie, reset, presentation and performance checks for every supported profile |

**Parallel work.** After 01, loader, serial, SH-2, sound, both PS6406B
lanes and PS6807 can progress independently. 06 and 07 share only the
port contract. 19 and 22 can prepare synthetic cabinet traces before the
first retail launch. Serialize shared schema and registry edits at
integration. After 15, PS3 completion and PS5 bring-up can overlap PS4.
25 can gather evidence immediately. Its unresolved hardware does not
block original boards. Every ticket that adds state updates the relevant
locks and witnesses in that ticket.

## 6. Intel N100 estimate and risks

**Planning estimate, low confidence.** No Psikyo implementation or
matching N100 trace exists in this study. These are sensitivity estimates
for one worker in Balanced, excluding presentation and archive loading.
The target is **at most 16.683 ms per field**, also check the native
16.667 ms at 60 Hz and 16.212 ms at the TGM rate. Use the tighter
deadline for sustained playback.

At 60 Hz the CPU has about 477,273 clocks. Assume 25–50 ns of host
time per emulated clock including bus and scheduler. That costs 11.9–23.9
ms. At 443 × 262 it costs 11.6–23.2 ms. A 60 Hz field contains about
698 FM updates × 36 operators and 621 wave updates × 24 slots. Allow
25–60 ns per operator or slot update, or 1.0–2.4 ms total before final
mix. Allow 0.4–0.9 ms for mixing, staging and other I/O. These unit costs
are explicit assumptions to replace with counters. They are independent
of guest clock claims in [§§1 and 5](README.md).

| Board | Assumed video time | Approximate total ms/field | Main risk after CPU |
|---|---:|---:|---|
| PS3-V1 | 1–3 ms | 14.3–30.2 | Daraku overlap and line blending |
| PS5 | 1–3.5 ms | 14.3–30.7 | Dense scaled objects, palette and priority reads |
| PS5V2, 224 lines | 1–3.5 ms | 14.3–30.7 | Similar hardware envelope. Sparse media alone adds no pixel work |
| PS5V2, 240 lines | 1.1–3.8 ms | 14.1–30.3 | Extra rows, tighter native deadline and list saturation |
| PS4, both heads | 0.8–2.5 ms | 14.1–29.7 | Up to 153,600 output pixels and two views, simpler objects |
| BM1045 / SK000420 | PS5 proxy only | 14.3–30.7 conditional | Re-estimate when CPU clock, logic and sound are identified |

The video allowances correspond roughly to 3–10 ns per candidate pixel
for four 320 × 224 layer visits plus object work, or two to three
visits per output pixel on PS4. Heavier overdraw can exceed
these estimates. One extra 10 ns per CPU clock adds **4.77 ms**. With
4 ms spent elsewhere, 60 Hz leaves about **26.5 ns per CPU clock**.
The folded CPU and board scheduling are the first profiling targets.
Full speed is at risk on every revision.

Measure fixed input sequences for boot, attract, service, crowded play,
a line-effect scene, a two-head update and high polyphony. Pin one
N100 core, record revision, preset, execution report, compiler, warm-up,
at least 600 measured fields, mean, p95, maximum and missed deadlines.
Compare native and host sample counts and state digests with Exact.
Report CPU retirements, grants, waits, DMA beats, IRQs, decoded objects,
covered pixels and active slots. Keep wall time outside the emulated
machine. Follow [top-bench](../../tools/top-bench.md).

If over budget, first remove redundant scheduler visits and derived
tile decodes without changing observable events. Then qualify guarded
CPU prefixes or blocks against the unaccelerated model, invalidating
on code changes, mode switches, IRQ, observation or unsafe bus access.
Fallback precedes side effects. Keep failure cases as reproducible
traces. Never elide the TGM logic polls identified in §6 of the study.

**Release risks.** PS6406B fetch and priority are the largest visual
uncertainties. OPL4 timing and the sample bus can stall boot even with
audio muted. U-6523 and U-6531 prevent a clean result for specific
sets until resolved. Separate comparison agreement, hardware verification
and missing media. A green synthetic run establishes only its own contract.
