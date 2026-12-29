<!-- SPDX-License-Identifier: MPL-2.0 -->
# IGS PGM implementation plan

2026-12-29 · Proposal · [Hardware study](README.md) · [Arcade family ADR](../../adr/0075-arcade-family.md)
· [U-5940 through U-5979](../../unknowns/RANGES.md)

## 1. Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | Add driver `pgm` to `Family::Arcade` and `System::Arcade` | One cabinet contract covers carts and integrated PCBs. Board revision selects wiring |
| D2 | Add exactly two production crates, `top-ics2115` and `top-arcade-pgm` | The synth has a self-contained pin interface, timing and native audio. The remaining custom logic currently has one board family |
| D3 | Use the existing 68000, Z80 and ARMv4T cores | Each CPU executes its own program. Extend the shared ARM bus continuation for FIQ before claiming IGS027A LLE |
| D4 | Deliver a plain P path and IGS003 first, then ARM and earlier protection families | Plain program, absent protection and complete ARM firmware are three different properties |
| D5 | Preserve absolute raster and native sound timing | DMA and IRQ4 cross frame boundaries independently of sample output |
| D6 | Start Exact and Play on the same model | Require a model and a differential test before accelerating anything |

Follow [CONTRIBUTING](../../../CONTRIBUTING.md), [VISION](../../VISION.md)
and [clean room](../../process/CLEAN-ROOM.md). Before each code milestone,
move the relevant contract into the implementing module's `//!` header,
including used-in revisions, ports, numbered quirks, unknown IDs and
numbered references with pinned file lines. Write tests from the contract.
Only the named captures have measured status. Mark tests derived solely
from a model `single-source`. No change to a project-wide baseline is implied.

## 2. Reuse audit and boundaries

Repository observations below refer to main at
`52e4d100c27b741f4a69fed64f1de65812439602`. Paths are relative to `crates/`.
All additions below are proposals. Hardware evidence follows the section
and source keys of the [study](README.md#references).

| Layer and location | Existing surface | PGM work |
|---|---|---|
| Chip · `top-m68000/src/engine.rs:423–438,587–617,650–660,1938–1939,2007` | Profiled CPU, timed requests, held start, transaction validation, `M68K` v4 | Use the original 68000 configuration. Board drives reset vectors, UDS/LDS, wait completion, IPL, autovector and DMA hold |
| Chip · `top-z80/src/state.rs:170–192,468–473,839–843`, `engine.rs:573–606` | Z80 state, suspend/resume and transaction checking, `Z80 ` v4 | Own RAM in board. Add machine-cycle BUSRQ/BUSAK integration, NMI edge tracking, INT level and 16-bit I/O decode. Verify bus release within a multi-cycle instruction |
| Chip · `top-arm/src/cpu.rs:92–153,696–727,756–770`, `bus.rs:62–100` | `Cpu` aliases `ArmCore<V4T>`. Banked registers, ARM/Thumb and `Lines.fiq` already exist. `step` uses a synchronous bus | Reuse execution semantics and exception entry. Add a neutral resumable interface for concurrent operation, detailed below |
| Chip · new `top-ics2115` | No PGM dependencies needed | Clock and reset, four byte ports, sample bus requests, serial/native stereo, IRQ, state. Validate independently with synthetic samples |
| Family · `top-arcade/src/driver.rs:7–147`, `romset.rs:17–128,355–418,457` | `BoardId`, `DriverInfo`, `GameDef`, `DriverRegistry`, layout assembly, hashes and load operations | Append `BoardId::Pgm` with next free stable number (7 is last at audit) and key `pgm`. Reuse the resolver |
| Family · new `top-arcade-pgm` | Follow typed regions and event boundary in `top-arcade-model1/src/lib.rs:55–145` | Own devices, memory, signals and board clock. Keep all filenames, archives, storage handles and UI outside |
| Time · `top-time/src/arcade.rs:1–55` | `ClockRatio` and `ArcadeTimebase`, domain 28 | Declare one board grid, derive all local phases. No new domain |
| Machine · `top-machine-arcade/src/drivers/mod.rs:49–246`, `run.rs:34–127` | Closed dispatch, registry, kernel and timestamped frame/audio sinks | Add `drivers/pgm.rs`, game and auxiliary tables, `ArcadeMachine::Pgm`, typed region conversion, deadlines, orientation and sink adaptation |
| State · `top-machine-arcade/src/state.rs:35–129,199–326,381–505` | Configuration identity, active driver state, blocks, cut validation and positional visitors | Add PGM parameter and active-state cases. Validate before mutating live state |
| Runtime · `top-runtime/src/family/arcade.rs:38–135,359–449,479` | Arcade launch, JAMMA ports, fixed save declarations and board-specific paths | Route new board through Arcade. Add multi-resource persistence for SRAM and calendar, plus per-set seed policy |
| Host · `top-arcade/src/cabinet.rs:4–50`, `nvram.rs:4–22`, `top-host-api/src/debug/family.rs:1–35` | Four players, common service/test vocabulary, battery and RTC kinds, family extension point | Preserve independent cabinet contacts and raw DIP reads. Add `top-host-api/src/debug/family/arcade.rs` for board inspection |

Use the CPS1/CPS2 boards as examples of 68000 and Z80 composition,
Frogger for a small cabinet lifecycle, CPS3 for multiple persistent
resources, System 32 and Model 1 for board-specific regions and clocks.
Keep their memory decoders, sound systems and protection outside PGM.
Register the two new members and architecture layers with the workspace
when implementing them. No dependency from a chip back to Arcade or a
board to the runtime.

### 2.1 Device split

- **`top-ics2115`** owns oscillator slots, sample/loop arithmetic, envelope
  precision, format conversion, timer counters and IRQ selection. Its
  input is clock edges, host operations and sample data. Its outputs
  include sample address/strobes, interrupt transitions and native
  stereo pairs. Distinguish a consuming read from a debugger peek.
  A standalone crate permits lane, timer and synthesis conformance tests
  without a running cabinet and later reuse with other sample wiring.
- **`top-arcade-pgm`** owns `regions`, `bus`, `clocks`, `igs026`,
  `v3021`, `igs023` (fetch, DMA, objects, mixer), `sound`, `cart` and
  `state` modules. Supply the PGM M bus, its 8-bit wiring and cabinet mix
  here. Keep reset wiring and actual fitted sockets in a typed board
  descriptor. Cartridge variants select no ASIC, IGS003, 025 with
  012/022/028, or 027A with one of three interfaces. No title strings
  enter devices. Extract another shared chip only when another board
  needs the same verified contract.
- **`top-arm`** owns the reusable CPU continuation. The existing
  `gba/mod.rs:26–40,156–244,376,971–1011` has resumable state and GBA
  context with an IRQ input. The generic instruction step already
  handles FIQ. Factor reusable transaction state out of the adapter or
  add a neutral adapter beside it. Preserve `ARM7` v2 and GBA behaviour.
  Support fetch/data, width, sequentiality, internal cycles, wait/retry,
  abort, reset, IRQ and FIQ. Serialize pipeline, register banks, masks
  and unfinished multiple transfers. A waiting access can resume
  without issuing the write twice. Compare completed instructions to
  the synchronous V4T core on a private test bus.
- **`cart/igs027a`** supplies little-endian bus mapping, private memory,
  fetch visibility, shared word lanes, mailbox, FIQ wiring, dual-bank
  ownership and clock. Reset at the original internal vector and run
  original firmware alongside the main CPU. No GBA peripherals or BIOS.
  Require matching internal and any fitted external images. Missing
  executable bytes, unauthenticated substitutes and unmodelled protected
  buses get separate diagnostics. A successful mailbox test alone
  cannot establish low-level emulation of a commercial set.

## 3. Media, cabinet and persistence

1. Declare the MAME-compatible `pgm` BIOS as an auxiliary `RomSetDef`.
   Use explicit BIOS selections for the actual boot revision and common T/M
   resources. Keep a test-only empty-slot configuration for M0. A PCB
   with local boot media declares only its own dependencies.
2. One `GameDef` per supported set. Use `parent` for inherited recipes,
   `archive_parent` only for an additional search container and
   `bios_sets` / `device_sets` for actual shared media. Match signatures,
   preserve ambiguity when several sets share a file and require the
   selected set's complete layout. Check length, CRC32 and SHA-1 against
   audited metadata. Quarantine suspect, missing and partial required parts.
3. Use `Raw`, `Word16Swap` and the even/odd `Byte16Low/High` operations
   per physical socket. Keep boot, P, common and cart T/M, A, B,
   protection data, ARM internal/external and factory seed regions
   distinct. Apply declared overlaps at the board select boundary.
   Reject unintended overlap, invalid lane widths and out-of-range
   reads during recipe validation. Preserve electrical holes in the
   actual bus. Test split, merged and non-merged containers for identical
   assembled content and configuration identity.
4. Bind orientation, panel, territory straps, local oscillator and
   protection interface to the board profile. Expose coin and service
   separately for both pairs of players. Extend the common input path
   if its single test contact loses information. Leave hypothetical
   matrix controls out until U-5942 has evidence. Rotate vertical
   titles after the native raster. Use `locales/<lang>/arcade.ftl` for
   future family strings and follow ADR-0023.
5. Declare `BatterySram` (131,072 bytes) and `RtcNvram` (versioned calendar
   payload), with separate keys and validated sizes. The existing
   256-byte battery declaration and first-resource lookup cannot cover
   these. Use a configured initial calendar and saved subsecond phase.
   No elapsed host time on load. Seed factory contents only when no
   save exists. Soft reset preserves both. A test of physical clear
   must use disposable local storage. Savestate restore must not silently
   overwrite a user's persistent files.

## 4. Scheduling and reproducibility

Use a **100 MHz Arcade grid**. One main cycle is five ticks, one IGS023
cycle two, one dot ten, one line 6,400 and one frame 1,689,600. Publish
the exact 15,625/264 refresh ratio. Derive Z80 from every fourth ICS
edge. Keep integer quotient and remainder for the 33,868,800 Hz and
32,768 Hz domains and the selected ARM oscillator. Compare fractional
deadlines by widened cross-products before rounding a wake-up to the
outer grid. Save the residue and last serviced edge. Never independently
round cycles or samples per frame.

Advance to the earliest pending device, bus, input, debug or kernel
cut. Settle earlier requests before sampling later ones. At a genuine
tie, provisionally resolve ownership, commit granted lanes, update
device levels and then sample CPU inputs. Record this as a testable
ordering choice (U-5941, U-5951, U-5963, U-5973). A denied CPU remains
at its pending request while other devices run. Preserve IRQ4 divider
phase across frame emission. A partial sprite transfer, split VRAM word,
armed NMI, pending FIQ or partial audio pass can straddle a cut.

Emit timestamped native audio. Adapt to the machine sink at its required
rate with deterministic integer phase and saved filter history. Drive
emulation only from guest time. Video presentation, audio buffering
and debugger clients may observe the board without changing deadlines.

## 5. Protection coverage

Representative set families, scoped to the pinned [sources](README.md#references).
Each row is `single-source` inventory evidence, including labels and
clocks from D:5597–5744 and A1:204–211, A2:139–156, A3:197–229.
**Candidate** means a full-size internal image is reported for that
specific pairing. It still needs provenance, correct board behaviour and
an unmodified reset-to-game trace. **Partial**, **missing** and **suspect**
do not qualify for authentic LLE. **Device** means a hardware interface
to model, with no established CPU firmware route. Nothing here claims a
working TopEmu game.

| Game / set example | Physical form | Interface and firmware assessment | Evidence and stage |
|---|---|---|---|
| Oriental Legend `orlegend` | Cart | Plain P, ASIC3 / IGS003 device and straps | D:563–588, O:4–84 · M2 |
| Dragon World II `drgw2` | Cart | Encrypted P, IGS012 overlay + IGS025 device | D:1016–1032,5791, C12:116–157 · M4 |
| Dragon World 3 / EX `drgw3`, `dwex` | Cart | IGS025 + IGS022, protected P and shared transfer engine | D:1214–1222,1384–1390, C22:353–450 · M4 |
| The Killing Blade `killbld` | Cart | IGS025 + IGS022, different trigger and I/O | D:2350–2358,2406–2417, C22:353–450 · M4 |
| Oriental Legend Super `olds` | Cart | IGS025 + IGS028 / ASIC28 device, incomplete command coverage | D:2676–2684,2738–2750, C28:176–224, J28:5–27 · M4 |
| Knights of Valour `kov`, Plus `kovplus` | Cart | 027A type 1, internal missing | D:1464–1470,1647–1653 · M3 audit |
| Knights of Valour Super Heroes `kovsh`, Plus `kovshp` | Cart | Type 1 China candidate for Super Heroes. Plus has substituted firmware | D:1818–1826,4259–4266, A1:28–55 · M3 |
| Photo Y2K `photoy2k` | Cart | Type 1, China candidate with conflicting reads. Verify before promotion | D:2039–2073 · M3 |
| Photo Y2K 2 `py2k2`, `pgm3in1`, Puzzle Star, Puzzli 2, Oriental Legend Super Plus `oldsplus` | Carts | Type 1 class, internal missing for these sets | A1:4–26, D:2202–2208,2257–2263,2604–2611,3610–3616,4201–4207,5814 · M3 audit |
| Knights of Valour 2 `kov2`, Nine Dragons `kov2p` | Cart | Type 2, 20 MHz. Hong Kong candidate for `kov2`. Suspect pairing for `kov2p` | D:2861–2872,3110–3121, A2:189–210 · M3 |
| Bee Storm / DoDonPachi II `ddp2` | Cart | Type 2, 20 MHz. China and Japan candidates only. Other regional images inferred | D:3280–3341,5626–5643 · M3 |
| Martial Masters `martmast` | Cart | Type 2, 22 MHz. US and China images listed with verification concerns | D:3718–3758,3787–3789,3819–3821, A2:222–230 · M3 |
| Dragon World 2001 / Pretty Chance | Cart | Type 2, 22 MHz. Japan candidates `dw2001` and `dwpc101j`. `dwpc` suspect | D:3472–3536,5647–5652 · M3 |
| Demon Front `dmnfrnt` / `dmnfrntpcb` | Cart / integrated PCB | Type 3 at 22 / 24 MHz respectively. Internal missing in both | D:3897–3906,3984–3994,5658–5661 · M3 audit |
| The Gladiator `theglad` / `thegladpcb` | Cart / integrated PCB | Type 3 at 22 / 33 MHz. Partial, first `188` hex bytes missing | D:4013–4026,4139–4148,5723–5730 · M3 audit |
| Spectral vs Generation `svg` / `svgpcb` | Cart / integrated PCB | Type 3, 33 MHz, same size missing prefix, distinct firmware identities | D:4523–4534,4623–4634,5734–5737 · M3 audit |
| Happy 6 `happy6` | Cart | Type 3, 24 MHz. Partial, separate graphics and sample scrambling | D:4657–4669, A3:204–229,843–865 · M4 |
| The Killing Blade Plus `killbldp` | Cart | Type 3, 33.8688 MHz. Full image reported from a bootleg. Original provenance unresolved | D:4491–4502,5715 · M4 |
| DoDonPachi DaiOuJou `ddp3`, `ddpdoj` and Black Label | Integrated Cave PCB | Type 1 style, internal missing. Separate BIOS and factory SRAM requirements | D:5207–5240,5346–5372, A1:1834–1840 · M3 audit |
| Ketsui `ket` and Espgaluda `espgal` | Integrated Cave PCBs | Type 1 style, internal missing. Direct program reset, different latch address from DaiOuJou | D:4784–4808,5154–5162, A1:1842–1855 · M3 audit |
| DaiOuJou location test `ddpdojp` | Separate test build, physical packaging to verify | Plain BIOS/program mapping in D. No inference about production silicon | D:5316–5342,5669 · M2 optional |

Audit clones independently. Bootlegs can change the processor,
interface and media even under the same archive parent [D:2003–2004,
5673,5681,5706]. Treat reports of simulations in other implementations
as leads for measurements. Missing firmware stays visible as missing
in **both** profiles. No fabricated reset code, region patches, instant
responses or silent substitutions.

## 6. State and identity

Follow [ADR-0075 section 2](../../adr/0075-arcade-family.md). Use `ARCD`,
first path byte below, other three bytes zero. New tags are proposed
allocations. Check uniqueness at implementation, append the layouts and
record only active instances.

| Path | Tag | Owner and contents |
|---|---|---|
| 0 | `ARC0` existing | Arcade cabinet ID, tick and DIP bank |
| 1 | `APGM` v1 | Board epoch, clocks and remainders, pending requests, grants, I/O edges, sound reset/latches, RTC serial and calendar state, audio adapter |
| 2 | `M68K` v4 | Existing CPU and pending bus continuation |
| 3 | `Z80 ` v4 | Existing CPU, suspended cycle, pending interrupt state |
| 4 | `IC21` v1 | Shared ICS host staging, 32 voice states, current slot, sample pipeline, partial sums, timers, IRQ scan cursor and pending causes |
| 5 | `PGMV` v1 | IGS023 beam, divider, lines, fetch and mixing state, partial VRAM transfer, DMA index and release, object cursors |
| 6 | `PGMC` v1 | Fitted cart logic, active overlay, port directions, transfer progress, mailbox, interrupt state and bank selection |
| 7 | `AV4T` v1 | Shared neutral ARM continuation when fitted, including pending transfer, pipeline and banked registers |

Give each RAM, palette, display buffer needed to resume a partial frame,
uploaded program and fitted private/shared memory a stable block ID.
Use one backing block per physical memory including all mirrors. Persist
mutable SRAM once in the snapshot. Exclude immutable ROM bytes, debugger
history and rebuildable caches. Reconnect pending pin levels on restore
without generating new edges. Reject illegal slot/beam ranges, ownership,
impossible event times or mismatched attachments before mutation.

Append board layouts to `schemas/arcade.lock`, chip layouts to
`schemas/shared.lock` and extend `crates/top-systems/tests/standalone_ids/arcade.rs`.
Retain existing witnesses. Version changed layouts and bump the PGM
epoch for changed observable behaviour. Bind board and interface, clock,
resource layout, assembled media digests (including firmware and required
factory image), region, DIP configuration and result-affecting execution
settings. Mutable save contents belong to state. Equivalent archive
arrangements must interoperate.

## 7. Milestones

| Stage | Dependencies and scope | Exit evidence |
|---|---|---|
| M0 · motherboard | Register Arcade driver, 68000, bus, SRAM/RTC, controls, clocks, BG and TX, palette, IRQ and DMA timing. BIOS-only diagnostic harness | Synthetic reset vectors and empty-slot service path, mirror and lane tests, 31-frame IRQ phase repeat, mid-DMA restore. Local BIOS screen where available. Record sound-dependent waits |
| M1 · audio | M0 plus shared ICS2115, uploaded Z80, arbitration, latches, native and cabinet output | Synthetic upload executes, nested NMI/INT and BUSAK pass. Port traces and sample hashes at 24/32 voices. Local BIOS audio test and calendar survive reload |
| M2 · plain P and complete video | M1 plus typed cart sockets, sparse objects, scaling, priority, IGS003 and four players | Original synthetic plain cart reaches attract loop. Exercise Oriental Legend's real I/O model, with local media test service, inputs and gameplay. Audit `drgw2` and `ddp2` as protected, verify precise rejection |
| M3 · ARM LLE and Cave | M2 plus neutral V4T transactions, all three buses, integrated boot maps and vertical presentation | Original ARM/Thumb test programs cover FIQ and banking. First commercial candidates `kovsh` and `ddp2j` with complete matching resources. Test Cave reset routing and missing firmware errors independently of playability |
| M4 · remaining ASICs | M2 for early devices and M3 for later variants. Model 012/025, 022 and 028 transfers, remaining media profiles and clone differences | Exercise commands, busy and completion, save during transfer, error paths and revision matching. Update each matrix row with evidence or a specific unresolved dependency |

A stage can establish board support while leaving individual sets
unsupported. Require the exact execution trace and a real local media
run before marking a commercial configuration playable. Do not equate
an external-media skip with a pass.

## 8. Execution profiles and verification

[Fast-path policy](../../process/FAST-PATHS.md) applies to every speed
trade. **Exact** runs timed buses, per-slot sound, fetch arbitration and
original ARM code. **Play** starts identical. A future proved path must
name its reference function, invariant, guard and fallback in its header,
be independently switchable and compare equal at every observable cut.
Keep proved paths state/movie compatible. Accepted paths require a
recorded decision and named comparison granularity. Approximate paths
must state the difference. Bind result-changing choices and data to
identity. No such paths or [hacks](../../process/HACKS.md) are proposed.

| Possible Play optimization | Guard and differential oracle |
|---|---|
| Cached T decode | Immutable socket mapping and same data version. Compare all pixels and preserve fetch grants and timing |
| Combine quiet ICS slots | No host access, timer, boundary, IRQ change or output cut in the interval. Compare accumulator, pending bits, timestamps and PCM |
| Advance an idle CPU | Proved side-effect-free reads and a known next writer or interrupt. Stop at DMA, peer, trace or debugger deadline. Compare bus-visible state |

Invalid guards immediately resume Exact. Disable optimizations during
single-step if they hide an observation. Neither a title nor a program
counter can supply a result. HLE is eligible only after matching an
existing exact mechanism. No clock throttling or host-time scheduling.

### Test ladder for implementation PRs

1. **Chip tests** — artificial ramps, impulses and alternating byte lanes.
   Check `0400` unity pitch, fractional interpolation, bank wrap,
   reflected overshoot, equal envelope limits, timer prescaler asymmetry,
   read acknowledgement and a second pending voice. Compare individual
   samples before resampling.
2. **Board tests** — test all bit lanes, DIP polarity, coin edges, RTC
   lock and rollover. In 31 frames expect 8,184 lines and 132 IRQ4
   periods. Verify 21 IGS023 clocks for a first-record terminator and
   5,121 for a full list. Shift the same VRAM request across each slot.
   Render an asymmetric object crossing each clip edge and an opaque
   behind-BG winner over a front object. Compare the native raster.
3. **Coprocessor tests** — write independent ARM and Thumb fixtures with
   banked-register sentinels. Pause at each beat of a multiple transfer.
   Test masked FIQ, a notification during acknowledgement, mixed byte
   enables, opposite banks, simultaneous select and read, and recovery
   from a wait with exactly one transaction committed.
4. **Machine tests** — run identical input movies with long and short
   slices and both profiles. Save one edge before, at and after each
   collision. Compare state, memory digests, frame pixels, PCM and event
   timestamps after restore. Negative cases include a changed BIOS,
   territory, oscillator, missing internal prefix and invalid save size.
5. **External checks** — compare documented analyser observations first.
   Record media hashes, board markings, settings, test script, milestone
   and first differing event. Keep raw media, captures containing game
   material, dumps and extracted assets outside the repository and PR.
   Public tests use only original synthetic data. Use the family debugger
   for non-consuming register views, grant/IRQ edges and timing counters.
   Never add family-specific methods to `Probe` or `WorkspaceCommand`.

## 9. Hardware questions

The reservation is split by component. Each entry gives the conflicting
evidence, provisional contract and proposed experiment.


| Entry | Component | Impact |
|---|---|---|
| [U-5940](../../unknowns/U-5940-pgm-irq-phase.md) | IGS023 interrupt phase | high |
| [U-5941](../../unknowns/U-5941-pgm-main-bus.md) | Motherboard bus decode | high |
| [U-5942](../../unknowns/U-5942-pgm-panel.md) | Cabinet wiring | medium |
| [U-5943](../../unknowns/U-5943-pgm-calendar.md) | V3021 calendar | medium |
| [U-5944](../../unknowns/U-5944-pgm-sound-grant.md) | IGS026 sound bridge | high |
| [U-5950](../../unknowns/U-5950-pgm-video-registers.md) | IGS023 register sampling | medium |
| [U-5951](../../unknowns/U-5951-pgm-vram-slots.md) | IGS023 VRAM slots | high |
| [U-5952](../../unknowns/U-5952-pgm-object-dma.md) | IGS023 object refresh | high |
| [U-5953](../../unknowns/U-5953-pgm-object-stream.md) | IGS023 colour and zoom phase | medium |
| [U-5960](../../unknowns/U-5960-pgm-ics-host.md) | ICS2115 host timing | high |
| [U-5961](../../unknowns/U-5961-pgm-ics-formats.md) | ICS2115 sample bus | medium |
| [U-5962](../../unknowns/U-5962-pgm-ics-envelope.md) | ICS2115 gain and envelope | medium |
| [U-5963](../../unknowns/U-5963-pgm-ics-irq.md) | ICS2115 interrupt arbitration | high |
| [U-5970](../../unknowns/U-5970-pgm-early-io.md) | IGS003, IGS012 and IGS025 | medium |
| [U-5971](../../unknowns/U-5971-pgm-transfer.md) | IGS022 and IGS028 transfers | high |
| [U-5972](../../unknowns/U-5972-pgm-arm-mailbox.md) | IGS027A type 1 mailbox | high |
| [U-5973](../../unknowns/U-5973-pgm-arm-fiq.md) | IGS027A FIQ and banking | high |
| [U-5974](../../unknowns/U-5974-pgm-arm-revisions.md) | IGS027A reset and revision identity | high |
| [U-5975](../../unknowns/U-5975-pgm-cave-pcb.md) | Cave PGM single boards | high |
