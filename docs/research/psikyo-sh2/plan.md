<!-- SPDX-License-Identifier: MPL-2.0 -->
# Psikyo SH-2 implementation plan

2027-01-01 · Proposal for [#5275](https://github.com/Tower-of-Power/topemu/issues/5275) · [Hardware and set matrix](README.md) · [ADR-0075](../../adr/0075-arcade-family.md)

**First game — Strikers 1945 II (`s1945ii`).** The 1 MiB program pair,
contiguous 32 MiB graphics, full sample device and known 256-byte seed
were verified locally. There is no auxiliary data socket to debug. Two
buttons and one screen suffice. Its service and late-stage row effects
make better early checks than a static title screen. Require a synthetic
diagnostic first. Target the first game at step 13 through a headless
board harness. Only this set needs a recipe at that point. Follow with
Gunbird 2 to exercise the relocated ports and data ROM, then TGM2 to
expose fractional timing. Start PS4 with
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
| `top-block/src/lib.rs:2–25`, [ADR-0095](../../adr/0095-foundation-b-block-execution-and-lockstep.md) | Block keys, execution budgets, page epochs, fallback and lockstep tools | Step 14 adds a shared SH-2 executor with delay slots, cache/array writes, CPU and DMA code changes, observer exits and deadline proofs |
| `top-multipcm/src/lib.rs:10–33,42–82,108–124,170–185,209–285`, `dynamics.rs:36–154` | Board-resolved sample reads, 12-byte directory, packed samples, envelope, LFO and level ramp | Compare wave formats and dynamics first at step 07. Share proven arithmetic through a library. Keep chip ports, rates and state separate |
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

Use the event loop and line composition in CPS-3
[#5284](https://github.com/Tower-of-Power/topemu/pull/5284) as design
precedents. At `5a67c07304600dbb932ed59b578f327e88007f2e`, see
`crates/top-arcade-cps3/src/lib.rs:254–299` and
`video/scan.rs:4–11,17–63,103–110`. These are repository observations.
The Psikyo fetch points remain provisional
[U-6504](../../unknowns/U-6504-psikyo-fetch.md).

* Run event to event from the first diagnostic. The grid represents time.
  Never walk its ticks in the production board loop. Advance to the
  earliest pending strobe, line or blank edge, timer,
  header completion, audio sample, EEPROM commit, reset, internal deadline
  or caller cut. Budget SH-2 execution to that boundary. Yield on an
  earlier bus request and recalculate deadlines after a device write or
  pin change. Round absolute edges using `DriverInfo::next_frame`.
  Preserve residue in both directions. The full model must stop inside a
  field, even when the host only requests whole frames.
* Until U-6501–6504 are settled, use this tie order in synthetic tests.
  Finish granted bus beats once, settle due chip and display events,
  recompute level pins, then admit DMA and CPU work. Trace ties separately.
  Retrying a posted transaction cannot read a serial pin or increment a
  wave address twice. A masked IRQ stays pending at its source.
* `crates/top-arcade-psikyo-sh2` holds the grid, the beam and the owner
  order (`clock.rs`, `event.rs`). Power-on is the entry to vertical blank.
  Blank lines come first, so blank entries fall on the frame edges of
  `DriverInfo::next_frame`. The phase is a model choice (U-6500).
* The sound chip counts its own input clocks as an absolute `u64` from
  power-on and never sees board ticks. Clock n falls on tick n ×
  `ticks_per_clock`. The chip reports the earliest clock at which its IRQ
  level, status or sample output changes without an access. An access at
  clock t first settles the chip through t, t included. A cut settles it
  through the last clock strictly before the cut. Where a caller cuts a run
  must never change the state. Wave reads go through a bus trait with a
  22-bit address, which the board resolves. The IRQ is a level. Native
  samples end every 768 clocks and FM updates every 684, listener or not.
* Compose by line. Walk the captured object list once for an unchanged
  line and emit clipped spans. Generate layer rows from their own scroll,
  scale and bank. Keep list position, priority and ordered blend inputs
  until resolving colours. One final palette index cannot express a
  translucent stack. Commit passed dots before a visible change or cut.
  A palette write can change remaining colours without repeating the
  object walk. Invalidate affected future spans on live source changes.
  Delay changes to latched data until the model's next capture. Test
  against a simple dot renderer and rebuild derived spans after restore.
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

**Wave reuse at step 07.** Start with `top-multipcm` and its fixtures
(`src/tests.rs:86–144,162–302,311–355`, revision in §2). Compare the
22-bit start, loop, negated length, five defaults, signed bytes and both
halves of packed 12-bit pairs against [the OPL4 format](README.md#synthesis-and-wave-memory).
Extract matching field and sample arithmetic into a pure library under
[the layer rules](../../../CONTRIBUTING.md#registering-family-chip-library-and-os-crates).
Keep both chips' saved layouts independent. Test that existing MultiPCM
vectors and state witnesses survive the extraction.

MultiPCM ignores header bit 23 and advances 28 voices every 224 clocks.
OPL4 uses both format bits, adds signed 16-bit samples and banked headers,
and advances 24 slots every 768 clocks. Retain OPL4 readback, damping and
pseudo-reverb. Compare envelope transitions, LFO phase and level ramps
at equal physical times before sharing any dynamics. MultiPCM's provisional
rates and interpolation (U-5741, U-5792) cannot settle U-6521.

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
or integration surface, L needs a subsystem and its own oracle. The last
column is the CI contract. Use generated programs, data and contacts
throughout. Host timing and game runs are separate evidence below. Each
ticket that adds state updates its locks and witnesses.

### First game

| ID | Deliverable | Size | Needs | Synthetic CI exit |
|---|---|---|---|---|
| 01 | Freeze profiles, event ownership, traces and ADR scope | S | — | Check clock conversions and signal owners. Reject incompatible video and harness combinations |
| 02 | Load swapped halfwords with stride and support ignored tails | M | 01 | Labelled lanes, reloads, parent overrides and skipped bytes yield exact regions. Reject odd lengths, overflow and tampered tails |
| 03 | Add 93C56 ×8 and shared state | M | 01 | Shift both top-bit values and cells 00/FF. Test all commands, disabled writes, abort and timed completion. Restore mid-bit and mid-busy. Keep 93C46 witnesses unchanged |
| 04 | Run SH7604 and PS3-V1 bus event to event with a diagnostic ROM | L | 01 | Compare timestamps and state to a tick oracle across reset, cached and uncached code, both IRQ levels, timer, DMA, blank and uneven cuts. A write advances the next deadline and a split transfer completes once |
| 05 | Measure the diagnostic and publish the first cost breakdown (§6) | M | 04 | Fixed runs give identical digests and work counts with counters on and off. A long idle interval visits only due events and cuts |
| 06 | Implement shared YMF278B ports, modes, deadlines and timers | M | 01 | Check first and subsequent status, masks, simultaneous overflow, IRQ release and reload clocks with output disabled. Save on the preceding edge |
| 07 | Compare MultiPCM first, then implement the wave bus and 24 slots | L | 06 | Exercise §4 shared vectors, 8/12/16-bit ramps, odd samples, loops, 1 MiB crossings, headers 383/384, readback, envelope, LFO, level ramp, damp and retrigger |
| 08 | Implement OPL3-compatible FM operators and buses | L | 06 | Key/release, feedback, four-operator and rhythm traces match independent channel and routing vectors before board mixing |
| 09 | Combine audio clocks, output pins and board routes | M | 07, 08 | Exactly 192 FM updates per 171 native samples. Isolate each pin, test mono and paired routing and compare one long run with uneven cuts |
| 10 | Declare only the s1945ii recipe and wire the PS3-V1 diagnostic harness | M | 02, 03, 05 | Load generated sibling fixtures through the same lane and seed operations. Assert cold and saved boot precedence, serial commit, two-button contacts, test, coin and start at the board port |
| 11 | Emit PS6406B object spans by line | L | 01 | Count one list walk per unchanged line. Bound unterminated lists. Check last draw, signed origin, both depths, flips and clipped 2 × 2 tiles with unity and fractional steps against a dot oracle |
| 12 | Generate PS6406B background rows by line | L | 01 | Change scroll, scale, priority, alpha and bank on consecutive rows. Compare wrap, tall bank transition, zero pen, BF/C0/FF and fill/overlay extremes to the dot oracle |
| 13 | Compose PS6406B by line and connect the first complete PS3-V1 harness | L | 09, 10, 11, 12 | Diagnostic reaches service and play markers with picture, PCM and sound IRQs. Reverse list order, tie priorities and swap rows. Compare to the dot oracle across live palette writes, cuts and list writes bracketing blank |

Step 13 is the first **s1945ii** comparison. Drive the board directly
with timed contacts and capture native scan order. This avoids waiting
for host presentation, movie support, other sets or independent audio
qualification. Repeat the cost check with the complete board.

### Shared execution, host and remaining boards

| ID | Deliverable | Size | Needs | Synthetic CI exit |
|---|---|---|---|---|
| 14 | Implement the shared SH-2 block engine on `top-block` and qualify the Psikyo bus | L | 05 | Lockstep with Exact through delay slots, IRQs, timer and cut boundaries. Modify code through cache arrays, aliases, DMA and CPU stores. Check observer exits, safe fallback and unchanged bus effects. Compare execution counts with 05 |
| 15 | Qualify OPL4 independently | M | 13 | Compare timer edges, bus reads and unmixed synthetic channel captures. Label comparison-only vectors and record unresolved discrepancies under U-6520–6522 |
| 16 | Register the Arcade driver, first game and save attachment | M | 13 | Test registry lookup, driver dispatch, frame, PCM, reset and 256-byte primary save via a test-only recipe. Reject misassembled regions and wrong save lengths |
| 17 | Add machine state, restore and rewind | M | 16 | Restore mid-DMA, during a serial write and midway through a blended line. Compare image, audio and state hashes after rewind. Reject wrong profile, seed identity and epoch before mutation |
| 18 | Connect host contacts, operator options and portrait presentation | M | 16 | Assert active-low port reads for held and released keys, region and test contacts. A top-left marker moves to bottom left at 224 × 320 and 3:4 on live and recovered frames |
| 19 | Record and replay Arcade movies | M | 17, 18 | Replay a save-backed start, held controls, reset and settings to equal hashes. Reject mismatched media, DIP, seat manifest and options before mutation |
| 20 | Add remaining five PS3-V1 recipes and controls | M | 18 | Check asymmetric graphics words in upper banks, forced region, auxiliary data boundary, fourth buttons and flash blend. Synthetic split and merged clones agree and keep distinct saves |
| 21 | Add three PS5 originals, relocated decode and jumpers | M | 14, 18 | A probe ROM writes each moved port and verifies that the old address no longer selects it. Read both ends of labelled data, exercise both A/B encodings and compare block and Exact traces |
| 22 | Add four PS5V2 recipes, sparse banks and high refresh | M | 21 | Probe populated pages and holes, both seed orders and conflicting four-way input. Count 464,264 clocks per TGM field across uneven cuts and many fields. Distinct clone saves survive reset |
| 23 | Add Mahjong device, encoder and multiplexers | M | 18 | Round-trip every key and Start through device state. Assert no-row, multiple-row and two-player returns. Separate joystick from encoded G-Taste contacts |
| 24 | Add G-Taste recipe and harness selection | M | 19, 22, 23 | A labelled seed swaps once, a user save survives reset, and a probe sees only the selected harness. Replay each panel action and verify sparse graphics boundaries |
| 25 | Compose PS6807 lists by line on two heads | L | 14 | Both heads share a tile and colour. Compare destination, skip/end, order, independent flip, clear and gain to a dot oracle at both heights |
| 26 | Add PS4 decode, IRQ, sample selectors and four players | M | 09, 25 | One level-4 request per paired field. Check every bank nibble, masked writes, active voice crossings and all four player bytes in both execution modes |
| 27 | Add Hot Debut recipe, paired presentation and view selection | M | 19, 26 | Drive four answer and credit inputs. Restore midway through an update and compare both heads. Cropping leaves state and PCM hashes invariant |
| 28 | Add five PS4 Mahjong recipes | M | 23, 27 | Scan two panels independently, replay simultaneous keys, mirror each labelled Integral lane and test the last populated and first empty 4 Ever page |
| 29 | Add both Lode Runner revisions | M | 27 | Distinct generated program pairs select separate saves. Check JP4, retry and four coin lines. Read unique tags through every sample window and check bank order after restore |
| 30 | Catalogue BM1045 and SK000420 separately | L | 21 | Synthetic signatures distinguish borrowed parts, ignored tails, logic records, program/data overlap, zoom and test RAM. Reject unsupported profiles with a specific reason |
| 31 | Qualify Balanced performance on all original profiles | M | 15, 20, 24, 28, 29 | Repeat 05 with loaded video and sound fixtures for every raster. Assert event, sample, frame and state equality against Exact. Apply §6 timing limits separately |
| 32 | Complete the compatibility and replay matrix | M | 30, 31 | Resolve exactly the 24 names in the study, with explicit support status. Generated equivalents of each supported profile pass cold/warm, save, movie, reset and presentation checks |

**Parallel work.** After 01, loader, serial, SH-2, sound and both
PS6406B paths can proceed independently. Split 07 and 08 after 06.
Start 14 as soon as 05 supplies the baseline. It can overlap the first
game and must land before either PS5 or PS4. After 13, run 15 alongside
registration. Split state and host work after 16. PS3-V1 completion,
PS5, panels and PS4 can overlap once their prerequisites land. Serialize
shared registry and schema edits. Evidence gathering for 30 can start
immediately. Unresolved conversions do not block the original boards.

### Separate evidence from commercial media

Use verified local media and disposable settings. Record the full media
identity, profile, input timeline, milestone, comparison and open unknowns.
A missing run stays unverified. CI can exercise each contract without
a commercial archive. A passing fixture alone establishes no game status.

| Step | Evidence to collect outside CI |
|---|---|
| 13, 16–19 | Start with s1945ii service, attract, coin, start and play. Compare late row effects and sound IRQs. Repeat in portrait through Arcade, save, reset and movie playback |
| 20 | Check Sol Divide graphics and Korean region, Daraku data, four buttons and flash, both Space Bomber versions and isolated settings |
| 21 | Start with Gunbird 2, compare its two sets and voices, then Strikers III. Check international labels and ROM diagnostics |
| 22 | Compare Dragon Blaze and Gunbarich pages and both TGM revisions' cadence, controls, saves and logic polls |
| 24 | Compare G-Taste factory and retained settings, both harnesses, recorded panel actions and graphics pages |
| 27 | Check Hot Debut answers, credits, audio and paired images for all four seats |
| 28 | Exercise both panels on all five Mahjong games. Check Integral mirrors and 4 Ever pages |
| 29 | Record versions A and B and their sample diagnostics independently, including bank writes and reads under U-6523 |
| 30 | Check chip inventory and compare sprite visibility with observation enabled and disabled. Retain U-6531 until resolved |
| 31–32 | Repeat the cost and replay protocol for supported sets. Record a hash-qualified result or a specific blocker for every set |

## 6. Intel N100 estimate and risks

**Measured warning.** [#5280](https://github.com/Tower-of-Power/topemu/issues/5280)
reports about 242 processor seconds for 20 emulated seconds of CPS-3
`sfiii3n` in a headless release build on desktop x86-64. That is about
12.1 times the available time, equivalent to about 202 ms per nominal
60 Hz interval. This single observation covers the whole CPS-3 board,
including its own fetch transformation, video, audio and scheduler.
It gives no isolated cost for the shared SH-2 and no N100 measurement.

**Planning estimate, low confidence.** Assume every original board risks
missing real time with instruction dispatch alone. Measure the SH-2,
cache, bus and scheduler first. The defensible figures before step 05
are work per field and the maximum time available for it. In Balanced,
allow at most **16.683 ms per field** on an Intel N100. Sustained playback
also has to meet the native period. Use the tighter limit below, based
on the provisional [clock and raster profiles](README.md#raster-and-interrupt-contract).

| Board | SH-2 clocks per field, approx. | Active pixels | Native ms | Likely additional cost |
|---|---:|---:|---:|---|
| PS3-V1 | 477,273 | 71,680 | 16.667 | Row scaling, Daraku overlap and blending |
| PS5 | 477,273 | 71,680 | 16.667 | Dense scaled objects, palette and priority reads |
| PS5V2, 224 lines | 477,273 | 71,680 | 16.667 | Same composition load at equal coverage despite sparse media |
| PS5V2, TGM | 464,264 | 76,800 | 16.212 | More rows, tighter deadline and logic polls |
| PS4 Mahjong | 477,273 | 143,360 | 16.667 | Two scanouts with independent gain |
| PS4 quiz and Lode Runner | 477,273 | 153,600 | 16.667 | Largest output and two views, simpler objects |
| BM1045 and SK000420 | Unknown | 71,680 in comparison | Unknown | Establish CPU, logic and sound before extrapolating |

At 60 Hz the shared sound workload is about 698 FM updates × 36 operators
and 621 wave updates × 24 slots. Four full background rows per scanline
on a 224-line PS6406B field mean 286,720 candidate pixels before objects.
Dividing the entire native period by the SH-2 clock count gives an
absolute ceiling of **34.9 ns per clock** with nothing left for other
work. For each profile, subtract the measured video, sound and other
costs from its deadline before dividing by its clock count. A change of
10 ns per clock moves the 60 Hz total by 4.77 ms. These are budget
calculations. Only measurements can establish attainable rates.

### Measurement and execution gates

1. **05, before integration.** Run the step 04 ROM in release mode on a
   desktop and the baseline N100. Separate cached arithmetic, uncached
   fetches, bus waits, DMA contention, timer wakeups and idle intervals.
   Record retirements, grants, waits, DMA beats, IRQs, scheduler visits
   and elapsed time per field. Report the gap to real time even when the
   CPU and bus alone exceed the deadline. Identify the largest cost and
   carry that workload into 14. Keep timers outside the guest.
2. **13 and 14.** Add separate video and audio loads and a combined
   replay. Count list walks, row rebuilds, covered pixels and active slots.
   Compare the same ROM with and without blocks. Report time saved, block
   hits, exit reasons and time still needed. Repeat the combined run once
   both steps land. Require a desktop real-time result before claiming
   playable speed. Keep over-budget profiles visible in the report.
3. **Each new board and 31.** Repeat with native raster and sample
   deadlines. Include boot, attract, service, crowded play, line effects,
   paired updates and high polyphony as applicable. Report misses for
   each profile separately. A passing mean cannot waive a late field.

Adapt the [top-bench protocol](../../tools/top-bench.md) to the Arcade
fixture. Pin one core and record revision, compiler, preset, execution
report and input identity. Warm up for 120 fields and measure at least
600, reporting mean, p95, maximum and misses. Measure plain wall time
separately from stage attribution. Compare event order, native and host
sample counts, frame, PCM and state digests with Exact. Keep host timing
thresholds out of shared CI.

**Block safety.** Limit each block to the earliest observable event.
Key it by execution mode and visible instruction bytes, respecting
stale cache contents when DMA changes backing RAM. Invalidate on changes
to visible code or cache mapping. Handle delay slots and interrupt
sampling at the same boundaries as Exact. Exit before an unproved bus
effect, observer or deadline. Discard compiled state on restore. Enable
only paths qualified under [FAST-PATHS](../../process/FAST-PATHS.md).
Never elide the TGM logic polls identified in §6 of the study.

**Release risks.** PS6406B fetch and priority are the largest visual
uncertainties. OPL4 timing and the sample bus can stall boot even with
audio muted. U-6523 and U-6531 prevent a clean result for specific
sets until resolved. Separate comparison agreement, hardware verification
and missing media. A green synthetic run establishes only its own contract.
