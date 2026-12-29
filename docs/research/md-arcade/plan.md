<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega Mega Drive-Based Arcade Boards Implementation Plan

- 2026-12-29 · Arcade drivers `segac`, `segac2`, `megatech`, `megaplay` · [hardware study](README.md)
- [U-6080..U-6109](../../unknowns/RANGES.md) · Audited against [`main` at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d)
- This plan allocates no board IDs, chunk tags, or dependencies yet. All System C/C2, Mega-Tech, and Mega Play execution and performance claims remain **unverified**.

**Shortest route.** Start with **System C (`bloxeedc`)** — it needs only a single MC68000 (`top-m68000`), `top-vdp` with an additive digital pixel-bus/`SPA/B` tap, `top-opn2` (`Config::YM3438`), `top-psg`, a `315-5296` I/O block, and external 2048-entry 15-bit palette RAM, with **zero Z80, zero protection, and zero µPD7759**. Next land standalone `crates/top-upd7759` and the clean-room protection interface to bring up **System C2** (*Columns*, *Borench*, *Thunder Force AC*, *Puyo Puyo*, *Ichidant-R*). Then extract kernel-free MD mainboard arbitration / I/O hooks to bring up **Mega-Tech** (with its secondary `315-5124`/`315-5246` monitor exposed via [ADR-0078](../../adr/0078-auxiliary-screen-parts.md) `CoreSession::aux`, plus SMS-cartridge reuse of `top-md::pbc` and `top-cart::sms`), followed by **Mega Play** (sharing the `CXD1095` I/O layer, adding shared IC36/IC37 RAM and EXP port handshaking, and compositing the `315-5246` `YS`-keyed overlay).

---

## 1. Architectural Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | Register board variants in `top-arcade` (`BoardId::SegaC2` covering C and C2 via board config, `BoardId::MegaTech`, `BoardId::MegaPlay`) under `Family::Arcade`. | [ADR-0075 §§1–3](../../adr/0075-arcade-family.md) owns set lookup, cabinet inputs, DIP banks, NVRAM, and dispatch. System C and C2 share an identical PCB except for µPD7759 population (`README.md` §2.1). |
| D2 | Create a standalone **`chip` crate `crates/top-upd7759`** (`layer = "chip"`, `#![no_std]`, `#![forbid(unsafe_code)]`, `#![deny(clippy::float_arithmetic)]`). | NEC µPD7759 uses a unique 16-state ADPCM algorithm (`README.md` §3.3) and is reused across System C2, System 16B, System 18, System 24, and Sega Pico. Follows `crates/top-msm6295` (`T8`) exactly: board supplies a `Rom` trait, state lives in `schemas/shared.lock`. |
| D3 | Isolate **`315-5296`** (System C/C2, System 18, System 24, Model 1/2) and **`CXD1095`** (Mega-Tech, Mega Play, X/Y-Board) as clean kernel-free `chip` crates (`top-sega-315-5296`, `top-cxd1095`) or extractable board modules. | Both are tiny (<200 LOC), stateless-bus CMOS I/O expanders with `Pod` latches reused across multiple Sega arcade families; keeping them chip-layer avoids cross-family coupling under `tools/arch_lint.py`. |
| D4 | Place board logic in kernel-free `family` crates (`top-arcade-segac2`, `top-arcade-megatech`, `top-arcade-megaplay` — or a shared `top-arcade-megatech` + `top-arcade-megaplay` pairing) wired into `top-machine-arcade`. | Under `tools/arch_lint.py`, `family` crates cannot depend on `top-core`. Keeping boards kernel-free mirrors `top-arcade-cps1`, `top-arcade-system32`, and `top-arcade-model1`. |
| D5 | Present Mega-Tech's secondary 9-inch SMS monitor through **[ADR-0078](../../adr/0078-auxiliary-screen-parts.md) `CoreSession::aux` (`AuxBank`, `AuxPixelFormat::Rgb888`)**, and Mega Play's `315-5246` overlay through a **single-screen 1280-column LCM compositor**. | Mega-Tech has two physically separate displays (14–19" main + 9" top menu/timer monitor) with independent geometry and update semantics (`AuxScreenDesc` 256×224 or 256×192, `Rgb888`). Mega Play mixes both VDPs onto one JAMMA CRT at a 4:5 pixel ratio (`README.md` §5.1). |
| D6 | Schedule all three boards on `DomainId::Arcade = 28` using an exact **`3 × XL2` (`161,079,525 Hz`)** rational grid (Print Club: `3 × 52,867,000 = 158,601,000 Hz`). | Matches `top-time::MCLK_TICKS = 3`, making every MD/C2/SMS divider an exact small integer (`18`, `21`, `24`, `30`, `45`, `126` ticks) with zero unit drift, while bridging System C2's `640 kHz` µPD7759 crystal and `48 kHz` audio via exact `u128` quotient + saved remainder (§3.1). |
| D7 | Enforce strict clean-room protection boundaries for System C/C2. | Implement the `$800000` FIFO/palette-base hardware interface only. Never commit proprietary protection tables from third-party drivers (`CLEAN-ROOM.md`). Protected sets remain inventory-only until verified with authorized/measured recipes or hardware captures. |
| D8 | Ship `Exact` profile first; derive any future fast paths strictly from the model. | Governed by [VISION.md](../../VISION.md), [FAST-PATHS.md](../../process/FAST-PATHS.md), and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md). No title-keyed hacks, no forced µPD7759 delays without hardware evidence, no BIOS HLE. |

---

## 2. TopEmu Crate Reuse Audit

Audited at commit `2e19e69f4257be9a15838d8b08dcaac3ed11185d`. **Important naming note:** TopEmu's Yamaha OPN2/OPN2C crate is **`crates/top-opn2`** (there is no `top-ym2612` crate in the workspace).

### 2.1 Existing Crate Audit Matrix

| Crate & Audited Paths | Layer | Direct Reuse Across Boards | Required Additive Boundary / Gap |
|---|---|---|---|
| **`top-m68000`** (`crates/top-m68000/src/lib.rs:1–120`, `engine.rs`, `state.rs`) | `chip` | **100% direct reuse** across System C/C2 (`XL2/6`), Mega-Tech (`MCLK/7`), and Mega Play (`MCLK/7`). Bus-cycle-exact, clock-agnostic, supports `/VPA` autovectors (vectors 26, 28, 30) and configurable TAS writeback. | None. System C/C2 confirms `/VPA` on IPL2 (YM3438), IPL4 (H-INT), IPL6 (VDP Z80-INT) with `BERR` tied high. |
| **`top-z80`** (`crates/top-z80/src/lib.rs:1–120`, `engine.rs`, `state.rs`) | `chip` | **100% direct reuse** (unused on System C/C2; **2 instances** each on Mega-Tech and Mega Play: MD sound/SMS Z80 + BIOS/menu Z80 `mtbios`). Clock-agnostic, full NMI/INT/IM0–2 support. | None. Assign distinct savestate paths for the two Z80 instances in `top-arcade-megatech` / `top-arcade-megaplay`. |
| **`top-vdp`** — MD `315-5313` (`crates/top-vdp/src/lib.rs:1–250, 1638–1885`, `ports.rs:670–1285`, `ports/render.rs:1225–1685, 2940–3000`, `ports/pbc.rs:1–405`) | `chip` | **~95% direct reuse**: Mode 5 raster, FIFO, DMA, sprites, planes, shadow/highlight, `z80_vint_edge()` / `z80_vint_end()` (`lib.rs:1839–1850`, directly feeds System C/C2 IPL6!), and PBC Mode 4 (`ports/pbc.rs`, directly serves Mega-Tech SMS cartridges!). | **Gap 1 (System C/C2):** `Ports::palette_attribution` (`ports/render.rs:1668–1685`) computes `(index, gain, backdrop)` but does **not** expose the hardware `SPA/B` (sprite vs background) pin or raw external color-bus code (`C5..C0` + `SPA/B` + gain) bypassing internal CRAM. Add a zero-cost opt-in `DotSink` raw digital pixel-bus callback (e.g., `DigitalBusDot { color: u8, sprite: bool, gain: Gain }`). |
| **`top-vdp::sms`** — SMS `315-5124` / `315-5246` (`crates/top-vdp/src/sms/mod.rs:267–526`, `ports.rs:61–138`, `raster.rs:220–420`, `render.rs:88–165, 940–960`) | `chip` | **~95% direct reuse**: Already models both `Revision::Sms1` (`315-5124`) and `Revision::Sms2` (`315-5246`) and exposes `Vdp::with_block_path(config, path)` (`sms/mod.rs:468`) for multi-VDP savestates. Drives Mega-Tech's secondary monitor and Mega Play's overlay directly. | **Gap 2 (Mega Play):** `VideoSignal` (`sms/render.rs:88–103`) emits resolved RGB222 `Active(u8)` / `Border(u8)` without exposing the `315-5246` hardware `YS` / foreground-vs-backdrop transparency flag needed to key the overlay onto the MD screen (`README.md` §5.1). Add an additive `ys: bool` field or companion method on `VideoSample` without altering existing SMS `VID2` pixel codes. |
| **`top-opn2`** (*no `top-ym2612` crate*) (`crates/top-opn2/src/lib.rs:495–650`) | `chip` | **100% direct reuse**: Already exposes both `Config::YM2612` (Mega-Tech / early Mega Play) and `Config::YM3438` (System C/C2; already proven in Arcade via `top-arcade-system32/src/audio.rs:156`), `Opn2::irq()` (System C/C2 IPL2), and `advance(u64::from(SLOT_TICKS), ...)`. | None. System C/C2 takes left channel (`pins[0]`) only for mono mixing; Mega-Tech and Mega Play mix stereo (`pins[0..2]`). |
| **`top-psg`** (`crates/top-psg/src/lib.rs:1–200, 843–968, 1310–1334`) | `chip` | **100% direct reuse** via domain-free methods `Psg::write`, `Psg::clock_input`, `Psg::output_sample` / `output_milli` (1× on System C/C2, 2× on Mega-Tech / Mega Play: MD VDP PSG + secondary SMS VDP PSG). | **Note:** `top_bus::Device` impl (`lib.rs:1310–1334`) rejects any domain other than `DomainId::Md`. Arcade drivers must step `Psg` directly via `clock_input()` on the `DomainId::Arcade` grid (same pattern as `top-opn2` in System 32), or parameterize `DomainId` if `Device` is ever needed. |
| **`top-md`** (`crates/top-md/src/lib.rs:1–30`, `decode.rs:1–120`, `board.rs:1–120`, `pbc.rs:1–160`) | `family` (`contains = ["top-sms"]`) | **High reuse for Mega-Tech and Mega Play** (unused on System C/C2, which has its own 68K decode and no Z80/TMSS): reuses `top_md::decode` (with board overrides for Mega Play `$A02000–$A03FFF` shared RAM and `$300000` instruction ROM), `Board::EARLY_NTSC`, and `top_md::pbc` for Mega-Tech SMS mode. | **Boundary note:** `top-core/src/md/` (`MdIsland`, `BoardState`, `scheduler.rs`) currently owns the scheduled 68K↔Z80 bus arbiter and lives inside `top-core`, which `family` crates cannot depend on (`tools/arch_lint.py`). Either extract a kernel-free MD bus-arbiter / Z80-bridge helper into `top-md` (or a shared `top-md-board` family crate) or compose Mega-Tech / Mega Play directly in `top-arcade-megatech` / `top-arcade-megaplay` using `top-md::decode` + chip crates (recommended for clean separation of Mega Play's 3-CPU shared RAM!). |
| **`top-sms` & `top-cart::sms`** (`crates/top-sms/src/lib.rs:1–36`, `board.rs:10–40`, `top-cart`) | `family` / `chip` | **Selective reuse for Mega-Tech SMS cartridges**: `top-cart::sms` provides the Sega `$FFFC–$FFFF` standard mapper (`SegaWiring`, `315-5235`) and SRAM handling; `top-sms::decode` documents SMS I/O conventions. | `top-sms/src/board.rs` binds `DomainId::Md` (`Z80_TICKS`); Arcade drivers should consume `top-vdp::sms`, `top-psg`, `top-z80`, and `top-cart::sms` directly on `DomainId::Arcade`. |
| **`top-io`** (`crates/top-io/src/lib.rs:667–1040`) | `chip` | **High reuse for Mega-Tech and Mega Play**: 3-button MD controller ports (`$A10001–$A1001F`), `pbc_pad_group` for Mega-Tech SMS mode. (Unused on System C/C2, which uses `315-5296`.) | **Gap 3 (Domain & EXP port):** `top-io/src/lib.rs:847, 879, 1001, 1015` hardcodes `DomainId::Md` in `Device` methods, and Mega Play wires `m_ioports[2]` (EXP port `$A10006–$A10007`, including `TH`) to the BIOS Z80 `CXD1095` chips plus overrides P1/P2 Start from BIOS. Add domain-free tick/read/write entry points and a raw pin-level EXP port callback on `top-io`. |
| **`top-arcade`** (`crates/top-arcade/src/driver.rs`, `romset.rs`, `cabinet.rs`, `nvram.rs`, `video.rs`) | `family` | **Direct reuse**: `BoardId`, `DriverInfo`, multi-bank `dips: &'static [DipBank]` (fits C/C2 2 banks, Mega-Tech 2 banks, Mega Play 3 banks!), `NvramDecl` (64 KiB `BatterySram` for System C/C2 Work RAM), `RomSetDef` (`bios_sets`, `parent`, `RegionId::Samples` for µPD7759, `RegionId::Other` for instruction ROMs / BIOS). | **Gap 4 (Multi-slot & aux inputs):** Add `BoardId` variants; define multi-slot cartridge assembly for Mega-Tech (1–8 slots + `megatech` BIOS) and Mega Play (1–4 slots + `megaplay` BIOS), starting with MAME-compatible single-slot sets (`mt_*`, `mp_*`) before exposing multi-slot cabinet racks. Add rotary dial (`Twin Squash`) and Mega-Tech `Select`/`Enter`/`Door` switches via typed panel extensions (following `system32::Panel` / `model1::DrivingInputs`). |
| **`top-machine-arcade`** (`crates/top-machine-arcade/src/drivers/mod.rs`, `run.rs`, `state.rs`) | `machine` | **Direct reuse**: Closed `ArcadeMachine` enum, `REGISTRY`, `Sink::frame_with_width` (already supports variable H32 256 px / H40 320 px widths on MD VDP!). | **Gap 5 (Aux screen & variable refresh):** Extend `Sink` with an optional auxiliary-screen callback (default no-op) so Mega-Tech pushes `315-5124`/`315-5246` `Rgb888` snapshots to `ArcadeSession`'s `AuxBank`, and adopt dynamic field deadlines for MD VDP H32/H40/V30/interlace mode changes (shared with Atomiswave/NAOMI). |
| **`top-session/src/arcade`** (`crates/top-session/src/arcade/mod.rs:1–200, 309–456`) | `session` | **Direct reuse**: `ArcadeSession`, `SaveSet` (supports 64 KiB System C/C2 battery SRAM), `CoreSession` lifecycle, DIP option wiring. | **Gap 6 (`CoreSession::aux`):** `ArcadeSession` currently inherits `CoreSession::aux() -> None`. Embed `Option<AuxBank>` (populated only for `BoardId::MegaTech`) and return `self.aux.as_mut().map(|b| b as &mut dyn AuxTap)` per [ADR-0078 §6](../../adr/0078-auxiliary-screen-parts.md#6-host-presentation-boundary-top-host-api-and-top-session). Zero cost for all single-screen boards. |

### 2.2 Proposed Crate Dependency Graph (`tools/arch_lint.py`-Compliant)

```text
top-runtime, top-session, top-content -> top-systems
top-systems -> top-machine-arcade

top-machine-arcade (machine)
  -> top-core, top-arcade
  -> top-arcade-segac2     (family)
  -> top-arcade-megatech   (family)
  -> top-arcade-megaplay   (family)

top-arcade-segac2 (family)
  -> top-m68000, top-vdp, top-opn2, top-psg, top-upd7759,
     top-sega-315-5296, top-audio

top-arcade-megatech (family, contains = ["top-md"])
  -> top-m68000, top-z80, top-vdp, top-opn2, top-psg,
     top-io, top-cart, top-cxd1095, top-audio
  [contains: top-md (which contains top-sms)]

top-arcade-megaplay (family, contains = ["top-md"])
  -> top-m68000, top-z80, top-vdp, top-opn2, top-psg,
     top-io, top-cxd1095, top-audio
  [contains: top-md]

NEW chip crates (layer = "chip", foundation deps only, #![no_std], #![forbid(unsafe_code)]):
  - top-upd7759       (NEC µPD7759 ADPCM speech; shared with System 16B/18/24, Sega Pico)
  - top-sega-315-5296 (Sega 315-5296 8-port I/O; shared with System 18/24, Model 1/2)
  - top-cxd1095       (Sony CXD1095 I/O expander; shared by Mega-Tech, Mega Play, X/Y-Board)
```

Every edge obeys `tools/arch_lint.py`: no chip-to-chip edges, no `family -> top-core` edges, no cyclic `contains`, and zero `std` or floating-point arithmetic in the core layer.

---

## 3. Scheduling, Presentation, Audio, and State Identity

### 3.1 Exact Integer Clock Grid (`DomainId::Arcade = 28`)

Using `ClockRatio::new(161_079_525, 1)` (`3 × 53,693,175 Hz`, matching `top_time::MCLK_TICKS = 3`) for standard boards — and `ClockRatio::new(158_601_000, 1)` (`3 × 52,867,000 Hz`) for Print Club — yields exact integer periods for every synchronous clock:

| Event / Clock | Divisor from `XL2` | Ticks on `3 × XL2` Grid | Boards |
|---|---:|---:|---|
| 1 Master clock (`MCLK`) | 1 | `3` | All three |
| System C / C2 MC68000 clock | 6 | `18` | System C / C2 |
| Mega-Tech / Mega Play MC68000 clock | 7 | `21` | Mega-Tech, Mega Play |
| YM3438 / YM2612 input clock / 1 FM slot (6 clocks) | 7 / 42 | `21` / `126` (`top_opn2::SLOT_TICKS`) | All three |
| MD VDP H40 dot / H32 dot | 8 / 10 | `24` / `30` | All three |
| MD VDP normal scanline (`3,420 MCLK`) / NTSC field (`262 lines`) | — | `10,260` / `2,688,120` (`59.922743 Hz`) | All three |
| Secondary SMS VDP input clock / dot | 5 / 10 | `15` / `30` | Mega-Tech, Mega Play |
| Z80 T-state & SN76489 PSG input clock | 15 | `45` (`top_time::Z80_TICKS`) | All three (PSG); Mega-Tech & Mega Play (both Z80s) |
| NEC µPD7759 `640 kHz` crystal (`XL1`) | asynchronous | Exact rational accumulator: `25,600 / 6,443,181` per tick (Print Club: `640 / 158,601`), remainder saved in `Pod` state | System C2 |
| Canonical `48,000 Hz` host PCM output | asynchronous | Exact rational accumulator: `640 / 2,147,727` per tick (Print Club: `160 / 528,670`), remainder saved in `Pod` state | All three |

**Tie-breaking order (exclusive cut, deterministic):** On identical ticks settle (1) VDP raster/FIFO/DMA dots and IRQ pin edges, (2) audio chip slots (YM3438/YM2612, PSG, µPD7759) and IRQ edges, (3) I/O & cabinet latches, (4) CPU cycles (on Mega-Tech / Mega Play: MC68000, MD Z80, BIOS Z80 in fixed canonical order).

### 3.2 Video and Audio Presentation

- **System C / C2:** Main screen `320×224` (H40) or `256×224` (H32) via `Sink::frame_with_width`, aspect `4:3`, upright (`Rot0`, with cabinet cocktail flip when `SW2` selects cocktail). Each digital VDP dot (`C5..C0`, `SPA/B`, gain) indexes the 2048-entry RGB555 external palette RAM (applying EPM5032 swizzle when `$800200` bit 2 = `0` and blanking to black when bit 0 = `1`). Audio mixes YM3438 left channel + VDP PSG + (C2) µPD7759 9-bit DAC into mono (duplicated to stereo `PcmBatch`), silenced when `315-5296` Port D bit 6 asserts `MUTE`, resampled deterministically to 48 kHz with integer FIR/box filter history saved in state.
- **Mega-Tech:**
  - **Main screen:** `315-5313` Mode 5 (`320×224` / `256×224`) for MD cartridges, or Mode 4 (`256×192` / `256×224`) for SMS-pinned cartridges via `Sink::frame_with_width`.
  - **Secondary screen (`ADR-0078`):** `315-5124` / `315-5246` renders into an `AuxScreenDesc { width: 256, height: 224, format: AuxPixelFormat::Rgb888, aspect: 4:3, mounting: R0, icon_count: 0 }` buffer committed to `ArcadeSession`'s `AuxBank` at each frame cut (path `DevicePath::port(1)` or cabinet-aux path; deterministic `AUX1` digest).
  - **Audio:** Stereo mix of YM2612 + main VDP PSG + secondary SMS VDP PSG (deterministic 48 kHz integer resampler).
- **Mega Play:**
  - **Single composited screen:** Render `315-5313` (320 or 256 columns) and `315-5246` (256 columns + `ys` mask) into a 1280×224 canonical raster (repeating each MD H40 pixel 4× or H32 pixel 5×, then overlaying each `315-5246` pixel with `ys == true` repeated 5×). Expose `aspect = 4:3` so presentation displays the exact CRT proportions of the stretched overlay.
  - **Audio:** Stereo mix of YM2612/YM3438 + main VDP PSG + secondary `315-5246` PSG.

### 3.3 Savestate Paths and Identity

Reserve distinct four-byte tags at implementation time, append layouts to `schemas/arcade.lock` (board chunks) and `schemas/shared.lock` (`top-upd7759`, `top-sega-315-5296`, `top-cxd1095`), and extend `crates/top-systems/tests/standalone_ids/arcade.rs`:

| Path | System C / C2 | Mega-Tech | Mega Play |
|---|---|---|---|
| `[0,0,0,0]` | `ARCD` / `ARC0` (board ID, tick, DIP banks) | `ARCD` / `ARC0` | `ARCD` / `ARC0` |
| `[1,0,0,0]` | Board schedule, control/protection latches, 64 KiB battery Work RAM, 2048×16 palette RAM, `315-5296`, audio resampler | Board schedule, MD 64 KiB Work RAM, 8 KiB MD/SMS Z80 RAM, active slot, BIOS 9-bit bank, 8×4 KiB banked BIOS RAM + 8 KiB BIOS RAM, 2× `CXD1095`, audio resampler | Board schedule, MD 64 KiB Work RAM, 8 KiB MD Z80 RAM, IC3/IC36/IC37 shared RAM, BIOS 9-bit bank & latches, 2× `CXD1095`, audio resampler |
| `[2,0,0,0]` | `top-m68000` | `top-m68000` | `top-m68000` |
| `[3,0,0,0]` | `top-vdp` (`315-5313`) | `top-vdp` (`315-5313`) | `top-vdp` (`315-5313`) |
| `[4,0,0,0]` | `top-opn2` (YM3438) + `top-psg` | `top-opn2` (YM2612) + `top-psg` | `top-opn2` (YM2612/YM3438) + `top-psg` |
| `[5,0,0,0]` | `top-upd7759` (C2 only; omitted on C) | MD/SMS `top-z80` + `top-md::pbc` / SMS mapper | MD sound `top-z80` |
| `[6,0,0,0]` | — | BIOS `top-z80` (`mtbios`) | BIOS `top-z80` (`mtbios`) |
| `[7,0,0,0]` | — | Secondary `top-vdp::sms` (`315-5124`/`5246`) + secondary `top-psg` | Overlay `top-vdp::sms` (`315-5246`) + secondary `top-psg` |
| `[8,0,0,0]` | — | `top-io` (MD controller ports) | `top-io` (MD controller + EXP port) |

Fingerprints bind board ID, board epoch, clock profile (standard vs Print Club), DIP bank selections, assembled ROM digest (including BIOS and populated slot set), and execution profile. Battery-backed Work RAM on System C/C2 is mutable save media (`SaveId` / `ADR-0070`).

---

## 4. Phased Implementation Milestones

```text
P0 (top-upd7759 + VDP SPA/B & YS taps + 315-5296 + CXD1095 + top-io hooks)
  ├──► P1 (System C: bloxeedc → columns) ──► P2 (System C2: borench, tfrceac, puyo, ichir, ribbit)
  └──► P3 (Mega-Tech: MD single-slot + ADR-0078 aux screen) ──► P4 (Mega-Tech: SMS /M3 + 8-slot switching)
         └──► P5 (Mega Play: 4-slot + IC36/IC37 shared RAM + 315-5246 YS overlay)
                └──► P6 (Debugger extensions, i18n arcade.ftl, full verification & profile audit)
```

| Done | Phase | Scope and Exit Criteria |
|---|---|---|
| [ ] | **P0 — Shared prerequisites** | Land `crates/top-upd7759` (standalone + slave modes, `Pod` state, synthetic ADPCM/silence/repeat/reset tests), `crates/top-sega-315-5296`, `crates/top-cxd1095`, additive `top-vdp` digital pixel-bus (`C5..C0`, `SPA/B`, gain) callback, additive `top-vdp::sms` `ys` transparency flag, and domain-neutral + EXP-port hook on `top-io`. Existing MD, SMS, and Arcade witnesses remain bit-identical. |
| [ ] | **P1 — System C bring-up** | Implement `crates/top-arcade-segac2` (System C mode), `drivers/segac2.rs`, and `romset/segac2.rs`. Boot a synthetic 68000 diagnostic exercising `$8C0000` RGB555 palette RAM, `$800200` display blank, `315-5296` `"SEGA"` ID + JAMMA/DIPs, VDP Z80-INT → IPL6, H-INT → IPL4, YM3438 → IPL2, and 64 KiB battery Work RAM. Verify owner media `bloxeedc` (zero protection) end-to-end: attract, coins, Start, playable frames, save/restore parity. Add clean-room `$800000` protection interface for `columns` (inventory-only until authorized/measured verification). |
| [ ] | **P2 — System C2 & full C2 coverage** | Enable `top-upd7759` at `$880000`, Port H ROM banking (A18:A17), Port C `/BUSY`, `CNT1` `/RESET`, and `$800200` bit 2 alternate palette swizzle. Verify synthetic multi-bank µPD7759 playback + swizzle + `$FF` NVRAM tests in CI; qualify owner sets (`borench`, `tfrceac`, `puyo`, `ichir`, `ribbit`, `twinsqua` dial, `puyopuy2`) against audio/video/timing expectations as protection recipes are verified. Defer Print Club camera/printer hardware. |
| [ ] | **P3 — Mega-Tech MD & dual-screen** | Implement `crates/top-arcade-megatech`, `drivers/megatech.rs`, and `CoreSession::aux` `AuxBank` plumbing in `top-session/src/arcade`. Boot synthetic dual-CPU + dual-VDP diagnostic verifying `mtbios` Z80 `$6000` 9-bit window reads of `$300000`, `CXD1095` DIP/coin/input reads, secondary SMS VDP `AUX1` digest, and main MD VDP output. Qualify owner `megatech` BIOS + single MD slot (`mt_beast`, `mt_sonic`): menu boot, coin→time countdown, game launch, timeout return to attract. |
| [ ] | **P4 — Mega-Tech SMS mode & 8-slot rack** | Wire `/M3` cartridge-pin switching to `top-md::pbc` + `top-cart::sms` (`SegaWiring`), runtime slot switching across 1–8 populated cartridges, and alarm/flash-screen/lockout latches. Qualify owner SMS sets (`mt_orun`, `mt_shnbi`, `mt_fz`, `mt_aftrb`) and mixed MD+SMS multi-slot switching without corruption or savestate drift. |
| [ ] | **P5 — Mega Play 4-slot & overlay** | Implement `crates/top-arcade-megaplay` and `drivers/megaplay.rs`: IC3/IC36/IC37 shared RAM (`$A02000–$A03FFF` 68K MSB-word quirk), EXP port handshake, BIOS-intercepted P1/P2 Start, 4-slot selection, and 1280-column `315-5246` `YS` overlay compositor. Boot synthetic 3-CPU shared-RAM + overlay keying test in CI; qualify owner `megaplay` Ver. 1 BIOS + `mp_sonic`, `mp_gaxe2`, `mp_sor2`, `mp_gunhe`, and investigate Ver. 2 / `mp_bio` / `mp_shnb3` (U-6103). |
| [ ] | **P6 — Tooling, debugger & profile audit** | Add side-effect-free board inspection to `crates/top-host-api/src/debug/family/arcade.rs` (System C2 external palette / µPD7759 state / `315-5296`; Mega-Tech active slot / timer / dual VDP state; Mega Play shared IC36 / overlay `YS` toggle). Add product strings to `locales/<lang>/arcade.ftl` and run `tools/i18n/sync.py lock && lint`. Publish measured Exact performance before evaluating any Play/Fast optimization. |

---

## 5. Verification and Fast-Path Policy

### 5.1 Media-Free CI Verification (Required Every PR)

All CI tests run with **zero proprietary ROMs, BIOSes, or protection tables** using project-authored 68000/Z80 micro-programs and synthetic µPD7759 ROM images:

1. **`top-upd7759` unit suite:** Verify header signature parsing (`5A A5 69 55`), out-of-range sample rejection, all four command opcodes (`00`, `00dddddd`, `01`, `10` even/odd nibble counts, `11` repeat loops), all 16 ADPCM states × 16 nibbles, `/RESET` mid-phrase abort, external bank switch + reset, slave-mode `/DRQ` streaming, and `Pod` state round-trip.
2. **System C/C2 deterministic fixtures:** Verify RGB555 bit packing (`xBGRBBBB GGGGRRRR`), Port H 4-bank selection, normal vs `$800200` bit 2 swizzle on both CPU R/W and display lookup, `SPA/B` sprite vs BG palette base separation, `$800200` bit 0 blanking, IPL2/4/6 interrupt priorities, `315-5296` `"SEGA"` ID + DDR latches, and 64 KiB battery SRAM persistence across cold reset.
3. **Mega-Tech deterministic fixtures:** Verify BIOS Z80 9-bit serial bank reads across `$300000`, 8×4 KiB banked RAM isolation per slot, MD↔SMS `/M3` slot switch reset cleanly resetting 68K/Z80/YM/VDP, and split-invariance of both main `VID2` and auxiliary `AUX1` screen digests across debugger cuts and savestate restores.
4. **Mega Play deterministic fixtures:** Verify 68000 word-write MSB semantics on `$A02000–$A03FFF` IC36 RAM, MD Z80 `$2000–$3FFF` coherence, BIOS Z80 `$8000–$FFFF` mode switching (`MP_ROM` vs `IC37`/`IC36` vs 68K ROM/I/O), EXP port pin exchange, and 1280-column `315-5246` `YS` overlay keying over both H32 and H40 MD output.
5. **Identity and archive tests:** Verify ZIP/7z/directory set resolution, split/merged/non-merged inheritance, corrupt-state load rejection preserving live state, and standalone identity witnesses in `crates/top-systems/tests/standalone_ids/arcade.rs`.

### 5.2 Owner-Media & Hardware Verification

Tests requiring owner-supplied ROMs or BIOS images skip cleanly in CI and report skipped sets explicitly. Every manual or automated owner-media capture records exact ROM/BIOS SHA-1s, board revision, DIP settings, input log, cut sequence, and first divergence against hardware or named single-source reference emulators (never committing media, dumps, or keys).

### 5.3 Execution Profiles and Fast-Path Policy

Per [VISION.md](../../VISION.md), [FAST-PATHS.md](../../process/FAST-PATHS.md), and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md):

- **Exact is the default and initial-only shipped profile.** All three boards run cycle-exact CPUs (`top-m68000`, `top-z80`), dot-accurate VDPs (`top-vdp`, `top-vdp::sms`), slot-accurate FM (`top-opn2`), and cycle-exact PSG/µPD7759.
- **Forbidden shortcuts:** No BIOS HLE (Mega-Tech/Mega Play BIOS Z80 always executes real firmware from reset), no title-keyed hacks, no forced coin/timer patches, no silent µPD7759 delay tuning without hardware measurements (any temporary workaround requires a registered entry in `docs/process/HACKS.md`).
- **Candidate future fast paths (only after Exact is green and profiled):**
  1. **Proved:** Idle-µPD7759 zero-output skip when `state == Idle`; `top-vdp` interior span coalescing when external palette bank and `$800200` control latch are unchanged across a scanline; `AuxBank` `unchanged` upload skipping on Mega-Tech when the menu monitor is static (`ADR-0078` §6.3).
  2. **Accepted / Approximate (must be explicitly guarded, switchable off, and qualified against Exact on identical inputs):** Wider Z80↔68000 synchronization slices during Mega-Tech / Mega Play idle polling loops when no shared RAM, EXP port, or `$6000` bank write is pending. Any profile that can alter observable timing binds into the machine fingerprint and requires a cold boot to switch.
