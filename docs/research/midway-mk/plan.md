<!-- SPDX-License-Identifier: MPL-2.0 -->
# Midway Arcade Mortal Kombat Implementation Plan

- Date: 2026-12-29
- Cabinet family: `arcade` ([ADR-0075](../../adr/0075-arcade-family.md))
- Hardware specification: [README.md](README.md)
- Reserved unknown range: `U-6450..U-6489` in [RANGES.md](../../unknowns/RANGES.md)
- Target boards & flagship sets:
  - **Midway Y-Unit**: `mkla4` (*Mortal Kombat* rev 4.0) and clones `mkla3`, `mkla2`, `mkla1`
  - **Midway T-Unit**: `mk` (*Mortal Kombat* rev 5.0, ADPCM), `mkr4`, and `mk2` (*Mortal Kombat II* rev L3.1, DCS 2K) + clones
  - **Midway Wolf Unit**: `umk3` (*Ultimate Mortal Kombat 3* rev 1.2, DCS 8K + dumped `PIC16C57` `U64`) + clones, and `mk3` (*Mortal Kombat 3* rev 2.1, audit/synthetic-ready; Exact execution gated on `U-6480`)
- Status: Phase 0 proposal. Reserves no `BoardId` values, schema lock entries, or crate manifests yet. No commercial compatibility claim is made before owner-media verification.

---

## 1. Architectural Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | One family crate `crates/top-arcade-midway` exposing three board profiles (`YUnit`, `TUnit`, `WolfUnit`), wired into `top-machine-arcade` with distinct `BoardId` variants (`MidwayYUnit`, `MidwayTUnit`, `MidwayWolfUnit`). | All three generations share the TMS34010, 8 MHz 506×289 scanout, dual-bank VRAM, and either Williams ADPCM or DCS sound, while differing in memory map, DMA generation, palette depth, and security. Distinct `BoardId`s keep epochs and state layouts clean under [ADR-0075 §2](../../adr/0075-arcade-family.md#2-time-and-state). |
| D2 | Five clean-room shared chip crates (`top-tms34010`, `top-m6809`, `top-adsp21xx`, `top-dcs`, `top-pic16c5x`) plus direct reuse of existing `top-ym2151` and `top-msm6295`. | No chip crate depends on another chip crate ([CONTRIBUTING.md](../../../CONTRIBUTING.md)). Standardizing on the canonical `top-adsp21xx` (ADSP-2105 / 2104 / 2115) and `top-dcs` (Midway DCS 2K / 8K / DCS2) crates planned by [Killer Instinct](../killer-instinct/plan.md#independent-dsp-and-dcs-chips) and [Midway Zeus](../midway-zeus/plan.md#one-dcs-interface-for-two-boards) ensures **one** shared DCS stack powers MK2, MK3, UMK3, Killer Instinct, and MK4 with zero duplication. |
| D3 | Model the TMS34010's 256-byte instruction cache and memory waits in Exact mode from M1. | UMK3's 17-entry palette update ring overflows on an unrealistically fast cacheless TMS34010 ([README §2.4](README.md#24-instruction-cache-srt-pixel-pipeline-and-interrupts)). Accurate timing removes MAME's per-title cycle-penalty hack completely. |
| D4 | Real `PIC16C57` execution on `crates/top-pic16c5x` — zero bypass hacks. | `umk3` supplies a verified 4,105-byte `U64` dump (`463_mk3_ultimate.u64`). `mk3` (undumped `U64`, `U-6480`) stays audit-only in Exact mode until a verified dump is available; never silently substitute a serial generator in Exact mode. |
| D5 | Exact-first scheduling on `DomainId::Arcade` (28) with checked rational deadlines; no wall-clock time or per-title hacks. | Matches [VISION.md](../../VISION.md), [FAST-PATHS.md](../../process/FAST-PATHS.md), and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md). Any future TMS34010/DMA2 fast path must be derived from and differentially tested against Exact. |
| D6 | Keep *Mortal Kombat 4* (`mk4`) out of this crate. | MK4 runs on Midway Zeus 1 (`TMS320C32` + 3D Zeus ASIC + stereo DCS2) and is owned by [docs/research/midway-zeus/plan.md](../midway-zeus/plan.md). |

---

## 2. Crate Ownership and Layer Map

Follow [CONTRIBUTING.md](../../../CONTRIBUTING.md): chip crates have zero chip-to-chip dependencies; family crates compose concrete chip instances statically; `top-machine-arcade` joins `top-arcade` and `top-arcade-midway` via closed `ArcadeMachine` dispatch.

| Crate / File | Layer | Status | Responsibility |
|---|---|---|---|
| `crates/top-tms34010` | chip | New | TI TMS34010 GSP: 32-bit bit-addressed bus, A/B register files + SP, `ST`, 256-byte 4-segment LRU instruction cache, field extract/insert, `PIXBLT`/`FILL`/`LINE`/`PIXT` (windowing, transparency, `PMASK`, all 16 Boolean + 6 arithmetic `PPOP`s), `SRT`, CRT timing (`HESYNC..REFCNT`), host interface, interrupts, `Stateful` (`T340`) |
| `crates/top-m6809` | chip | New | Motorola MC6809 / MC6809E: full 8/16-bit ISA (pages 0, `0x10`, `0x11`), indexed addressing modes, `SYNC`/`CWAI`, `IRQ`/`FIRQ`/`NMI`/`RESET`, cycle-stepped bus continuation, `Stateful` (`M689`) |
| `crates/top-adsp21xx` | chip | New (shared with KI/Zeus) | Analog Devices ADSP-2105 first (extensible to ADSP-2104/2115 for Zeus/Seattle): 24-bit PM / 16-bit DM Harvard core, ALU/MAC/Shifter + secondary banks, DAG1/DAG2 circular & bit-reverse addressing, zero-overhead `DO` loops, boot sequencer, timer, SPORT1 autobuffer DMA, `Stateful` (`AD21`) |
| `crates/top-dcs` | chip | New (shared with KI/Zeus) | Shared Midway DCS board glue (2K / 8K / DCS2 variants): external shared 24-bit SRAM (2K or 6K) + 8K private 2K DM SRAM, ROM paging, boot-byte feed, host input/output latches, reset & status flags, `AD1851` serial receiver, `Stateful` (`DCS0`) |
| `crates/top-pic16c5x` | chip | New | Microchip PIC16C54/55/56/57/58 baseline 12-bit MCU: 33-op ISA, 2-level stack, banked RAM (72 B on C57), `OPTION`/`TMR0`/prescaler/`WDT`, `TRIS` & Ports A/B/C pin callbacks, `Stateful` (`P16C`) |
| `crates/top-ym2151` | chip | **Existing** | Yamaha YM2151 OPM FM synth (`YM21`) — reused directly on Williams ADPCM sound board |
| `crates/top-msm6295` | chip | **Existing** | OKI MSM6295 4-channel ADPCM (`M629`) — reused directly on Williams ADPCM sound board |
| `crates/top-arcade-midway` | family | New | Y-Unit, T-Unit, and Wolf Unit board topologies, memory maps, VRAM/palette/auto-erase, DMA v1 & DMA2 blitters, Williams ADPCM board glue (`AMSA`), wiring of shared `top-adsp21xx` + `top-dcs`, Y/T security PALs, Wolf PIC16C57 wiring, cabinet I/O, rational scheduler, audio resampler |
| `crates/top-arcade` | family | Existing | Add `romset/midway.rs` MAME set declarations (`mkla4`, `mk`, `mk2`, `mk3`, `umk3` and revisions), DIP banks, CMOS NVRAM declarations; append `BoardId::MidwayYUnit`, `MidwayTUnit`, `MidwayWolfUnit` atomically with Wave 3 dispatch updates |
| `crates/top-machine-arcade` | machine | Existing | Add `src/drivers/midway.rs`, register games in `drivers/mod.rs`, extend `ArcadeMachine`, `run.rs`, and `state.rs` active-driver visitation |
| `crates/top-session` | host | Existing | Extend exhaustive `BoardId` handling in `src/arcade/mod.rs` atomically when new `BoardId` variants land |
| `crates/top-host-api/src/debug/family/arcade.rs` | host | **New** | Side-effect-free Midway inspector (TMS34010 cache/I/O regs, DMA v1/2 command log, VRAM bank peek, ADPCM/DCS latch status, PIC16C57 port pins) |
| `locales/<lang>/arcade.ftl` | i18n | Existing | Midway cabinet labels, DIP names, and board descriptions (sync with `tools/i18n/sync.py`) |

> **Shared-crate coordination note**: `top-adsp21xx` and `top-dcs` are the single canonical crates shared across Midway MK (`mk2`, `mk3`, `umk3`), Killer Instinct (`kinst`, `kinst2`), and Midway Zeus (`mk4`). Whichever track lands first defines the ADSP-2105 + DCS 2K/8K contract and leaves clean extension points for ADSP-2104 stereo DCS2.

---

## 3. Rational Clock Grid & Scheduling

All Midway MK cabinets share `DomainId::Arcade` (28) on an exact integer tick grid with zero floating-point drift:

- **Proposed master grid**: **`1,200,000,000` ticks/s** (1.2 GHz — exact integer multiple of every main CPU, video dot, 6809/OKI, DCS, PIC, and 48 kHz host audio clock, while `YM2151` at `3,579,545 Hz` advances via an exact rational accumulator on the same grid):
  - Y-Unit TMS34010 `INCLK` (48 MHz): **25 ticks** (`LOCALCLK` 6 MHz = **200 ticks**)
  - T-Unit / Wolf Unit TMS34010 `INCLK` (50 MHz): **24 ticks** (`LOCALCLK` 6.25 MHz = **192 ticks**)
  - Video dot clock (8 MHz): **150 ticks** (1 scanline of 506 dots = **75,900 ticks**; 1 frame of 289 lines = **21,935,100 ticks** → exact `4,000,000 / 73,117 ≈ 54.70684 Hz`)
  - Williams ADPCM `MC6809E` (2 MHz): **600 ticks**; `OKI MSM6295` (1 MHz): **1,200 ticks** (÷132 sample = **158,400 ticks**)
  - Williams ADPCM `YM2151` (3,579,545 Hz): carried with exact rational Bresenham/numerator-denominator accumulator (`1,200,000,000 / 3,579,545` ticks per master clock) so NTSC colourburst frequency has zero rounding drift
  - Midway DCS `ADSP-2105` (10 MHz): **120 ticks** (SPORT1 31,250 Hz mono sample = **38,400 ticks**)
  - Wolf Unit `PIC16C57` (4 MHz osc / 1 MHz instruction cycle): **300 ticks** / **1,200 ticks**
  - Host stereo output (48,000 Hz): **25,000 ticks**

**Event-driven advancement**: Jump directly to the next due edge (TMS34010 instruction/cache beat, DMA completion, scanline/DPYINT/auto-erase edge, 6809/ADSP/PIC step, YM2151/MSM6295/SPORT1 sample, or host audio cut). Tie-break deterministically at equal ticks: external inputs/reset → DMA/scanline completions → sound/PIC clocks → IRQ sampling → TMS34010 commit. Never step empty ticks.

---

## 4. Savestate Identity & Schema Lock Plan

Checked against current `schemas/shared.lock` and `schemas/arcade.lock` — **every proposed four-byte tag below is free and non-colliding**. Keep machine tag `ARCD` and common header `ARC0` v1 at path `[0,0,0,0]` ([ADR-0075 §2](../../adr/0075-arcade-family.md#2-time-and-state)).

### Shared chip chunks (registered once in `schemas/shared.lock`)

Shared chip layouts live exclusively in `schemas/shared.lock`; board instances reference these tags at their active paths below without re-registering them in `schemas/arcade.lock`.

| Tag | Version | Crate | Saved State |
|---|---:|---|---|
| `T340` | 1 | `top-tms34010` | `PC`, `ST`, `A0..A14`, `B0..B14`, `SP`, 256-byte cache tags/valid/LRU/words, all 28 I/O regs, pending IRQs, SRT buffer, pixel/field continuation |
| `M689` | 1 | `top-m6809` | `A`, `B`, `DP`, `X`, `Y`, `U`, `S`, `PC`, `CC`, `SYNC`/`CWAI` state, IRQ/FIRQ/NMI edge latches, bus continuation |
| `AD21` | 1 | `top-adsp21xx` | Primary/secondary ALU/MAC/Shifter regs, `DAG1/2` (`I/M/L`), `PC`/loop/status stacks, internal 1K PM + 512W DM, boot progress, timer & SPORT1 autobuffer state |
| `DCS0` | 1 | `top-dcs` | Shared Midway DCS 2K/8K/DCS2 glue: external shared 24-bit SRAM (2K or 6K) + 8K private 2K DM SRAM, ROM bank latch, host input/output latches, reset & status flags, `AD1851` serial receiver |
| `P16C` | 1 | `top-pic16c5x` | `W`, `PC`, 2-level stack, `STATUS`, `FSR`, `TMR0`, `OPTION`, prescaler, `WDT`, `SLEEP`, `TRIS A/B/C`, `PORT A/B/C` latches, 72 B banked RAM |
| `YM21` | existing | `top-ym2151` | Existing shared layout (untouched) |
| `M629` | existing | `top-msm6295` | Existing shared layout (untouched) |

### Midway board instance paths (`schemas/arcade.lock` + shared references)

Board-specific tags (`AMYB`, `AMYV`, `AMTB`, `AMTV`, `AMWB`, `AMSA`) append to `schemas/arcade.lock`; rows marked *(shared)* reference layouts already locked in `schemas/shared.lock`.

| Path `[n,0,0,0]` | Board(s) | Tag | Lock File | Version | Saved State |
|---:|---|---|---|---:|---|
| 0 | All | `ARC0` | `arcade.lock` | 1 (existing) | Board ID, tick, first DIP bank |
| 1 | Y-Unit | `AMYB` | `arcade.lock` | 1 | Scheduler phases, second DIP bank, 128 KiB DRAM, 32 KiB CMOS + page/enable, Y-Unit control reg, `P5C090` protection FIFO/index, cabinet inputs, audio resampler phase |
| 2 | Y-Unit | `AMYV` | `arcade.lock` | 1 | 512 KiB VRAM, **all 8,192 mapped read/write xRGB555 palette words (16 KiB)** so upper-word writes survive restore, DMA v1 regs & in-flight timer, auto-erase pending line, beam & partial frame |
| 1 | T-Unit | `AMTB` | `arcade.lock` | 1 | Scheduler phases, second DIP bank, 512 KiB DRAM, 16 KiB CMOS + arm, watchdog counter, T-Unit control reg, MK1/MK2 PAL state, cabinet inputs, audio resampler phase |
| 1 | Wolf Unit | `AMWB` | `arcade.lock` | 1 | Scheduler phases, second DIP bank, 512 KiB DRAM, 48 KiB CMOS + arm, I/O shuffle table & control latches, watchdog, PIC port latches, cabinet inputs, audio resampler phase |
| 2 | T-Unit / Wolf | `AMTV` | `arcade.lock` | 1 | 1 MiB VRAM, 32K × xRGB555 palette RAM, DMA2 18 regs + in-flight timer, GFX bank offsets, beam & partial frame |
| 3 | All | `T340` | `shared.lock` *(shared)* | 1 | Active TMS34010 CPU instance |
| 4 | Y-Unit / T-Unit (ADPCM) | `AMSA` | `arcade.lock` | 1 | Williams ADPCM board glue: 8 KiB 6809 RAM, 43 B hidden RAM, ROM/OKI bank latches, `AD7524` DAC latch, host command/talkback latches, IRQ-clear hold timer |
| 5, 6, 7 | Y-Unit / T-Unit (ADPCM) | `M689`, `YM21`, `M629` | `shared.lock` *(shared)* | 1 / existing | Active sound CPU and audio chips |
| 4 | T-Unit (DCS) / Wolf | `DCS0` | `shared.lock` *(shared)* | 1 | Active shared `top-dcs` instance (2K or 8K variant) |
| 5 | T-Unit (DCS) / Wolf | `AD21` | `shared.lock` *(shared)* | 1 | Active `top-adsp21xx` instance (ADSP-2105) |
| 6 | Wolf Unit | `P16C` | `shared.lock` *(shared)* | 1 | Active `top-pic16c5x` instance (PIC16C57 `U64`) |

Append new shared chip entries (`T340`, `M689`, `AD21`, `DCS0`, `P16C`) to `schemas/shared.lock`, new Midway board entries (`AMYB`, `AMYV`, `AMTB`, `AMTV`, `AMWB`, `AMSA`) to `schemas/arcade.lock`, and add directory/fingerprint/file witnesses to `crates/top-systems/tests/standalone_ids/arcade.rs`. Bind board ID, behaviour epoch, clock grid, DIPs, and assembled ROM + PIC digest into the machine fingerprint; keep mutable CMOS battery bytes outside the fingerprint.

---

## 5. Parallelizable Milestone Roadmap (Crate-Overlap-Free Waves)

Work is partitioned into four waves so parallel agents never edit the same crate or lock file concurrently:

### Wave 1 — Independent Shared Chip Crates (5 parallel tracks, zero crate overlap)

| Track | Crate | Scope & Unit Gate |
|---|---|---|
| **W1-A** | `crates/top-tms34010` | Full TMS34010 ISA, bit-field `MOVE`, 256-byte 4-segment LRU cache, `PIXBLT`/`FILL`/`LINE`/`PIXT` (all 16 Boolean + 6 arithmetic ROPs, windowing, transparency, `PMASK`), `SRT`, CRT/DPYINT registers, host interface, interrupts, `T340` `Stateful` |
| **W1-B** | `crates/top-m6809` | Full Motorola MC6809E ISA, all indexed addressing modes, `IRQ`/`FIRQ`/`NMI`/`SYNC`/`CWAI`, cycle accuracy, `M689` `Stateful` |
| **W1-C** | `crates/top-adsp21xx` | Full ADSP-2105 ISA (shared with KI/Zeus), ALU/MAC/Shifter + secondary banks, DAG1/2 circular/bit-reverse, `DO` loop/PC/status stacks, boot loader, timer, SPORT1 autobuffer, `AD21` `Stateful` |
| **W1-D** | `crates/top-dcs` | Shared Midway DCS 2K & 8K glue (extensible to DCS2 for Zeus): external 24-bit shared SRAM + 8K private DM SRAM, ROM paging, boot-byte stream, host latches, `IRQ2`, `AD1851` serial sink, `DCS0` `Stateful` (no dependency on `top-adsp21xx`) |
| **W1-E** | `crates/top-pic16c5x` | Full baseline 12-bit PIC16C5x ISA (PIC16C57 profile), 2-level stack, 4-bank 72 B RAM, `TMR0`/`WDT`/prescaler, `TRIS`/Ports A/B/C callbacks, `P16C` `Stateful` |

### Wave 2 — Board Subsystems & Pure ROMset Declarations (2 parallel tracks, zero crate overlap)

| Track | Crate | Scope & Gate |
|---|---|---|
| **W2-A** | `crates/top-arcade-midway` | Build Y-Unit, T-Unit, and Wolf Unit boards composing W1 chips (`top-tms34010`, `top-m6809`, `top-adsp21xx`, `top-dcs`, `top-pic16c5x`) + existing `top-ym2151` & `top-msm6295`: memory maps, VRAM dual-banking, Y-Unit auto-erase & 6-bpp pen map, DMA v1, DMA2 (scaling, clipping, 1–8 bpp, pre/post RLE skip), Williams ADPCM board (`AMSA`), Y/T PALs, Wolf PIC16C57 bridge, 1.2 GHz rational scheduler |
| **W2-B** | `crates/top-arcade` *(ROMset data only — no `BoardId` enum edits yet)* | Add `romset/midway.rs` verified MAME set declarations (`mkla4` + `mkla1..3`, `mk` + `mkr4`, `mk2` + clones, `mk3` + clones, `umk3` + `umk3r11`/`r10`), DIP banks, CMOS NVRAM declarations, and synthetic ROMset loader tests (leaving `BoardId` unchanged so W2-B compiles standalone without touching downstream crates) |

### Wave 3 — Atomic `BoardId` Registration, Machine Wiring, Savestates & Locks (single atomic landing)

Appending variants to `BoardId` requires updating exhaustive matches across `top-arcade`, `top-machine-arcade`, and `top-session` in **one atomic PR** so every commit compiles independently:

- Append `BoardId::MidwayYUnit`, `BoardId::MidwayTUnit`, and `BoardId::MidwayWolfUnit` (+ `BoardId::key()`) in `crates/top-arcade/src/driver.rs`.
- Wire `crates/top-machine-arcade/src/drivers/midway.rs`, `drivers/mod.rs`, `run.rs`, `state.rs`, and `ArcadeMachine` dispatch arms.
- Update exhaustive `BoardId` match arms in `crates/top-session/src/arcade/mod.rs`.
- Append shared chip layouts (`T340`, `M689`, `AD21`, `DCS0`, `P16C`) to `schemas/shared.lock` and board-specific layouts (`AMYB`, `AMYV`, `AMTB`, `AMTV`, `AMWB`, `AMSA`) to `schemas/arcade.lock`.
- Add standalone identity witnesses in `crates/top-systems/tests/standalone_ids/arcade.rs` and localized cabinet strings in `locales/<lang>/arcade.ftl` (followed by `tools/i18n/sync.py lock` and `lint`).

### Wave 4 — Debugger Extensions & Owner-Media Qualification

- Add side-effect-free Midway inspection commands under `crates/top-host-api/src/debug/family/arcade.rs` (TMS34010 cache/registers, DMA blit trace, VRAM bank viewer, ADPCM/DCS status, PIC16C57 pins).
- Run owner-media qualification on a machine holding verified user ROMsets (tests skip cleanly in CI without external media):
  1. **`mkla4`** (Y-Unit MK1) — boot, POST, CMOS persist, DMA v1 + auto-erase, ADPCM music/speech, 6-button attract & match.
  2. **`mk`** (T-Unit MK1 rev 5.0) — boot, DMA2 unscaled/clipped blits, T-Unit PAL, ADPCM sound parity.
  3. **`mk2`** (T-Unit MK2 rev L3.1) — boot, DMA2 fractional scaling + large GFX ROM bank bit 7, DCS 2K boot/SPORT1 audio, MK2 PAL.
  4. **`umk3`** (Wolf Unit rev 1.2) — boot through **real `PIC16C57` `U64` firmware**, 48 KiB CMOS, DCS 8K audio, 6-button + Run harness, and confirm UMK3's 17-entry palette circular buffer stays clean with 256-byte cache timing (zero hacks).
  5. **`mk3`** (Wolf Unit rev 2.1) — media audit verified; Exact boot remains gated on `U-6480` until a verified `U64` PIC dump exists.

---

## 6. Synthetic Test Strategy (Media-Free CI)

Every wave lands with deterministic, project-authored synthetic fixtures requiring zero commercial ROMs:

1. **TMS34010 suite (`top-tms34010`)**: Arbitrary bit-offset `MOVE` field extraction/insertion (widths 1..32, signed/unsigned), 256-byte 4-segment LRU cache hit/miss/flush cycle verification, all 16 Boolean + 6 arithmetic `PPOP`s, `PIXBLT` linear/XY/expanded with windowing modes `0..3` & transparency & `PMASK`, `SRT` bulk VRAM row copy, `DPYINT` + `INT1` priority and `ST.PB` mid-`PIXBLT` interrupt-and-resume.
2. **Sound & MCU suites**:
   - `top-m6809`: Instruction/flag/cycle matrix covering all 3 opcode pages, indexed indirect modes, `IRQ`/`FIRQ`/`NMI`, `SYNC`/`CWAI`.
   - `top-adsp21xx` + `top-dcs`: Synthetic 4-byte-packed boot stream into PM, MAC saturation/rounding, DAG circular wrap & bit-reverse, zero-overhead nested `DO` loops, timer IRQ, DCS 2K vs 8K SRAM aliasing/paging, and SPORT1 autobuffer emitting a deterministic mono PCM ramp at 31,250 Hz.
   - `top-pic16c5x`: All 33 baseline instructions, 4-bank FSR addressing, 2-level stack wrap, `TMR0` prescaler, and a synthetic Midway-style `PORTA`/`PORTB`/`PORTC` challenge-response firmware running at 4 MHz.
3. **End-to-end synthetic cabinets (`top-arcade-midway` & `top-machine-arcade`)**:
   - **Synthetic Y-Unit**: Boots authored TMS34010 ROM, exercises DMA v1 (normal, X-flip, constant-colour fill, `INT1` completion), Y-Unit hardware auto-erase, CMOS 4-page switch, and sends a command to an authored 6809 ROM driving `top-ym2151` + `top-msm6295` + `AD7524` DAC.
   - **Synthetic T-Unit & Wolf Unit**: Exercises DMA2 fractional `SCALE_X`/`SCALE_Y`, banked clip windows (`DMA_CONFIG` bit 5), compressed pre/post skip rows across 1/4/6/8 bpp, DCS 2K vs 8K shared-SRAM aliasing and PCM output, and Wolf Unit real `PIC16C57` serial exchange.
   - **Savestate cut invariance**: Save, destroy, and restore mid-`PIXBLT`, mid-DMA2 blit, mid-ADPCM command hold, mid-DCS SPORT1 word, and mid-PIC16C57 clock edge; assert bit-identical subsequent frames, PCM samples, and final state against uninterrupted execution.

---

## 7. ADR-0075 MAME Media Interoperability Strategy

Follow [ADR-0075 §3](../../adr/0075-arcade-family.md#3-media-contract):

- **Packaging invariance**: Support merged, split, and non-merged ZIP, 7z, and loose directories for `mk`, `mkla4`, `mk2`, `mk3`, `umk3` and declared clones (`mkla1..3`, `mkr4`, `mk2r*`, `mk3r*`, `umk3r*`). Match every member strictly by byte length, CRC32, and SHA-1 regardless of filename inside the container.
- **Complete Y-Unit recipe with `archive_parent` (no T-Unit region inheritance)**: The ADR-0075 resolver (`crates/top-arcade/src/romset.rs`) replaces inherited loads only when `(region, base, lane)` match individually — it does **not** replace an entire region. Because Y-Unit `mkla4` uses linear 6-bpp planar `Graphics` ROMs whereas T-Unit `mk` uses 4-way byte-interleaved `Graphics` ROMs, `mkla4` (and `mkla1..3`) must be declared as a **complete, self-contained Y-Unit recipe** (`parent: None`, declaring its own `MainCpu`, `Graphics`, `AudioCpu`, and `Samples` loads) with **`archive_parent: Some("mk")`** for split/merged MAME archive container lookup (following the existing conversion recipe pattern in `crates/top-arcade/src/romset/cps3.rs`), explicitly bound to `BoardId::MidwayYUnit` while `mk` binds to `BoardId::MidwayTUnit`.
- **PIC firmware region**: Declare `463_mk3_ultimate.u64` under `RegionId::Other` (dedicated PIC slot) on `umk3`/`umk3r11`/`umk3r10`, validated by exact 4,105-byte length, CRC32, and SHA-1 before boot. Keep all ROM/PIC bytes out of commits, tests, and savestate fingerprints (hash only).
