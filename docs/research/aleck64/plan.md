<!-- SPDX-License-Identifier: MPL-2.0 -->
# Seta Aleck 64 implementation plan and crate reuse audit

- **Date:** 2026-12-29
- **Arcade driver key:** `aleck64` ([ADR-0075](../../adr/0075-arcade-family.md))
- **Hardware study:** [README.md](README.md)
- **Unknown range:** [`U-6110..U-6129`](../../unknowns/RANGES.md)
- **Audited revision:** [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d)
- **Status:** Research and architecture plan only. No board ID, chunk tag, lock
  row, Cargo dependency, or driver code is added here. All execution and
  performance claims remain **unverified**.

## 1. Shortest path and scope

Aleck 64 is the highest-reuse arcade target TopEmu can add because the VR4300,
RSP, RDP, Joybus, and all six small RCP interfaces (`MI`, `VI`, `AI`, `PI`,
`RI`, `SI`) **already exist as kernel-free crates**. The shortest path to a
working commercial E92 title is:

1. Minimal parameterization of `top-n64` (remove retail-only assumptions on
   `Cic`, `Region::External`, `Pif`, and `Board::new` RDRAM sizing) without
   altering any retail N64 behaviour, epoch, or savestate layout.
2. Add `top-arcade-aleck64` (family) for the Aleck 64 board wrapper:
   `CIC-NUS-5101`, optional CPU-only auxiliary SDRAM, JAMMA/DIP/coin/service/test
   adapters, and per-title save/panel profiles.
3. Add `drivers/aleck64.rs` in `top-machine-arcade`, ROM recipes in
   `top-arcade/src/romset/aleck64.rs`, and multi-save/panel plumbing in
   `top-session/src/arcade/`.
4. Bring up **Exact** first with a synthetic Aleck 64 diagnostic ROM, then a
   standard-joystick E92 title (*Star Soldier: Vanishing Earth* or
   *Kuru Kuru Fever*), then remaining E92 titles, then Mahjong panels
   ([U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md)), and
   finally *Magical Tetris Challenge* on the E90 PCB once its extra playfield
   video chip is specified
   ([U-6125](../../unknowns/U-6125-aleck64-mtetris-extra-video-chip.md)).

## 2. Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | Register as `BoardId::Aleck64`, key `"aleck64"`, under `Family::Arcade` / `System::Arcade`. | [ADR-0075 §1](../../adr/0075-arcade-family.md#1-registration-and-layers): arcade cabinets share the Arcade entry, MAME-style set resolution, DIP/NVRAM model, and `DomainId::Arcade = 28`. |
| D2 | **No machine-to-machine edge.** Do not depend on `top-machine-n64` from `top-machine-arcade`. | Preserves TopEmu layer rules. Reuse chip crates (`top-vr4300`, `top-rsp`, `top-rdp`, `top-joybus`) and the kernel-free family crate `top-n64` directly. |
| D3 | Create a dedicated family crate `top-arcade-aleck64` rather than placing Aleck 64 logic inside `top-machine-arcade/src/drivers/aleck64.rs` alone. | Follows ADR-0075 §1 ("a large hardware family can live in `crates/top-arcade-<board>`"): keeps Aleck 64 board delta, `CIC-NUS-5101`, auxiliary SDRAM, and panel/I/O logic kernel-free and unit-testable without `top-core`. |
| D4 | Keep `top-n64` retail N64 identity untouched. Parameterize via additive APIs or opt-in traits/variants. | Retail `N64C` (`schemas/n64.lock`), `BEHAVIOUR_EPOCH`, and `U-5100..U-5199` must not regress or churn when adding Aleck 64. |
| D5 | Run Aleck 64 on `DomainId::Arcade = 28` using `ClockRatio::new(267_750_000_000, 1)` (matching ADR-0059 §2 NTSC grid). | Exact whole-tick periods for 93.75 MHz CPU (`2,856`), `Count` (`5,712`), 62.5 MHz RCP (`4,284`), NTSC VI/AI (`5,500`), Joybus bit (`1,071,000`), and 48 kHz host audio (`5,578,125`). Revise if [U-6111](../../unknowns/U-6111-aleck64-clocks-and-rcp-revision.md) reveals a different crystal. |
| D6 | Exact first; offer no Play profile until qualified under [FAST-PATHS.md](../../process/FAST-PATHS.md) and ADR-0076. | Follows [VISION.md](../../VISION.md). Note that ADR-0059 §9's retail N64 Play work (T/R/C) can be reused later once qualified independently on Aleck 64. |
| D7 | No PIF ROM or key bytes in the repo; Exact requires owner's verified PIF ROM by SHA-1. Direct boot stays a separately identified option. | Matches [ADR-0059 §6](../../adr/0059-nintendo-64-family.md#6-start-of-the-machine) and [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). |
| D8 | Park *Magical Tetris Challenge* (`mtetrisc`, E90) as inventory-only until [U-6125](../../unknowns/U-6125-aleck64-mtetris-extra-video-chip.md) is specified. | Avoids blocking the 10 E92 titles on an undocumented playfield video chip. |

## 3. TopEmu crate reuse audit

Audited at commit `2e19e69f4257be9a15838d8b08dcaac3ed11185d`. Every crate below
was inspected directly on disk.

| Crate / module | Current layer & deps | Reuse verdict | Exact parameterization / delta required |
|---|---|---|---|
| **`top-vr4300`** (`src/lib.rs`, `src/step.rs`, `src/bus.rs`, `src/blocks.rs`) | `chip`, depends on `top-softfloat`, `top-state` | **Reuse as-is** | Zero hardware changes needed. Aleck 64 runs the same big-endian VR4300 (`µPD30200`) at 93.75 MHz. Pass `PRId` explicitly at construction (`Cpu::new(prid)`). Existing `DecodedBlocks` stays optional for future Play qualification. |
| **`top-rsp`** (`src/lib.rs`, `src/sp.rs`, `src/execute.rs`, `src/timing.rs`) | `chip`, depends on `top-state` | **Reuse as-is** | Zero changes needed. Scalar core, 128-bit CP2 vector unit, DMEM/IMEM, SP registers, and timing model are identical. |
| **`top-rdp`** (`src/lib.rs`, `src/dp.rs`, `src/pipeline.rs`, `src/batch.rs`, `src/cost.rs`) | `chip`, depends on `top-bus`, `top-state` | **Reuse as-is** | Zero changes needed. Software rasterizer, TMEM, `BatchQueue` worker support, and `COST_REVISION` are host-type-free and identical. E90 *Magical Tetris Challenge* extra video overlay will be a separate compositor unit in `top-arcade-aleck64`, never hacked into `top-rdp`. |
| **`top-joybus`** (`src/lib.rs`, `src/frame.rs`, `src/controller.rs`, `src/eeprom.rs`, `src/pak.rs`) | `chip`, depends on `top-state`, `top-time` | **Reuse + small extension** | Reuse `Frame`, `parse`, `run`, `Request`/`Reply`/`Answer`, `Controller`, `Eeprom` (4 Kbit / 16 Kbit), and CRC/address checks as-is. **Extension:** add a cabinet input adapter (or custom Joybus device implementing the same handler closure passed to `Pif::before_block_read`) for hybrid digital/analog panels and, once [U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md) is settled, the Mahjong panel device. |
| **`top-n64`** (`src/map.rs`, `src/board.rs`, `src/rdram.rs`, `src/pif.rs`, `src/cic.rs`, `src/cartridge.rs`, `src/pi.rs`, `src/si.rs`, `src/vi.rs`, `src/ai.rs`, `src/scan.rs`, `src/clock.rs`, `src/boot.rs`) | `family`, depends on `top-bus`, `top-joybus`, `top-rdp`, `top-rsp`, `top-state`, `top-vr4300` | **Reuse + minimal targeted parameterization** | Detailed file-by-file breakdown in [§3.1](#31-detailed-top-n64-parameterization-checklist). |
| **`top-machine-n64`** (`src/machine.rs`, `src/schedule.rs`, `src/output.rs`, `src/run.rs`, `src/state.rs`, `src/plugs.rs`) | `machine`, depends on `top-core`, `top-n64`, chips | **Do NOT depend on; mirror pattern** | Cannot be imported by `top-machine-arcade` (no machine-to-machine edges). Reuse its proven **tie order** (`schedule.rs:10-44`: Video, Audio, Pif, Serial, CartridgeWrite, Cartridge, Save, Display, SignalTransfer, Signal, Processor), **audio box-averaging converter** (`output.rs`), **VI `Beam` line stepper** (`output.rs:48-119`), and **`Rdram` page-fill initialization** (`state.rs:51-72`). Consider extracting pure, kernel-free helpers (e.g., `Beam` or `Converter`) into `top-n64` only if both machines share them cleanly without breaking `schemas/n64.lock`. |
| **`top-arcade`** (`src/driver.rs`, `src/romset.rs`, `src/cabinet.rs`, `src/nvram.rs`, `src/video.rs`) | `family`, depends on `top-state`, `top-time` | **Reuse + additive entries** | Add `BoardId::Aleck64` and `key() -> "aleck64"` (`src/driver.rs:9-31`). Add `src/romset/aleck64.rs` using `RegionId::Other(n)` for PIF BIOS, cartridge ROM, and E90 extra CHR/video ROMs. Use `DipBank` (`src/cabinet.rs:77-127`) for `DIPSW1` and `DIPSW2`. Note `PlayerInput` (`src/cabinet.rs:7-20`) only has 4 directions + 6 buttons + Start (`MASK = 0x7ff`), so analog axes and Mahjong keys require a typed panel input extension (mirroring `model1::DrivingInputs`). |
| **`top-machine-arcade`** (`src/drivers/mod.rs`, `src/run.rs`, `src/state.rs`) | `machine`, depends on `top-arcade`, `top-arcade-*`, `top-core` | **Reuse + new driver arm** | Add `top-arcade-aleck64` dependency, `pub mod aleck64;`, register games + `aleck64` BIOS auxiliary `RomSetDef` in `REGISTRY` (`src/drivers/mod.rs:49-105`), add `ArcadeMachine::Aleck64(Box<aleck64::Cabinet>)` (`src/drivers/mod.rs:124-132`), add `DriverConfig::Aleck64(...)` (`src/state.rs:24-33`), and wire `from_game` / `power_on` (`src/run.rs:34-150`). Review `Parameters::continuations: [u64; 2]` (`src/state.rs:40, 82-92`) to bind VR4300 + RSP continuation identity (or board epoch). |
| **`top-session/src/arcade/`** (`src/arcade/mod.rs`, `state.rs`, `devices.rs`, `debug.rs`) | host session | **Reuse + multi-save & dynamic VI** | Three concrete gaps exist today (detailed in [§3.2](#32-top-session-src-arcade-and-host-gaps)). |

### 3.1 Detailed `top-n64` parameterization checklist

1. **`src/map.rs:115-146, 159-188` (`Region`, `ANSWERS`, `decode`):**
   - `Region::External` (`0x8000_0000..=0xFFFF_FFFF`) currently has mask `0`
     (`ANSWERS`), so any access stops the VR4300 for good (`board.rs:584-612`).
   - Retail `ProcessorBus` hard-calls `map::decode(address)` and handles only
     retail regions (`board.rs:585, 616-672`).
   - **Minimal change:** Parameterize `ProcessorBus` with an optional board
     extension hook (static generic type parameter, zero-cost `()` default for
     retail N64) that intercepts unmapped/external physical addresses (Aleck 64
     CPU-only SDRAM, dedicated DIP/coin/I/O latches, or E90 extra video chip)
     **before** falling back to `ANSWERS` stop logic.
2. **`src/rdram.rs:241-256` (`Rdram::new`):**
   - Currently takes `expansion_pak: bool`, choosing either `RDRAM_BYTES`
     (4 MiB) or `RDRAM_EXPANDED_BYTES` (8 MiB).
   - **Minimal change:** Works as-is for both 4 MiB and 8 MiB once
     [U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md) settles
     E90 vs E92 fitted capacity. `Board::new(expansion_pak)` (`board.rs:312`)
     passes it straight through.
3. **`src/pif.rs:138-167, 456-493` & `src/cic.rs:28-36, 130-169` (`Cic`, `CHECKSUMS`, `Pif`):**
   - `Cic` (`pif.rs:462-476`) only has 6 variants (`Nus6101..Nus6106`), and
     `Pif`'s `pod_struct!` bounds `cic: u8 => 0..6` (`pif.rs:159`).
   - `CHECKSUMS` (`cic.rs:28-36`) is a fixed `[_; 6]` array indexed directly by
     `usize::from(self.cic)` (`pif.rs:396, 434`).
   - **Minimal change:** Keep `Cic` enum / `CHECKSUMS` untouched for retail
     `N64C` **OR** add `Cic::Nus5101 = 6` carefully with a retail schema check
     (note: widening `0..6` to `0..7` in `pod_struct!` changes `Pif`'s schema
     hash — check `schemas/n64.lock`!). **Safer zero-churn option:** allow
     `top-arcade-aleck64` to pass a `CicProfile { seed: u8, expected: u64, challenge: ChallengeKind }`
     or keep a separate Aleck 64 PIF wrapper sharing the joybus framing and
     command constants (`boot::*`, `run::*`) from `top_n64::pif`. This guarantees
     zero `schemas/n64.lock` version bump for retail N64 while still waiting on
     [U-6116](../../unknowns/U-6116-aleck64-cic-5101-checksum-and-challenge.md).
4. **`src/cartridge.rs:29-42, 195-247` (`SaveKind`, `Slot`, `CartridgeBus`):**
   - `Slot` already implements `CartridgeBus` with PI domain 1 ROM
     (`0x1000_0000..`) and domain 2 SRAM/Flash (`0x0800_0000..=0x0FFF_FFFF`),
     plus Joybus channel 4 EEPROM (`Eeprom4k`, `Eeprom16k`).
   - `ROM_BASE` and `SAVE_BASE` match Aleck 64's PI map. Note `Slot::read`
     handles arbitrary `rom.len()` (including <= 32 MiB) and returns `open_bus`
     past EOF. Reuse `Slot` and `Chips` directly for E92 titles!
5. **`src/pi.rs`, `src/si.rs`, `src/mi.rs`, `src/ai.rs`, `src/vi.rs`, `src/scan.rs`, `src/ri.rs`:**
   - All reuse **as-is**. `top-n64/src/pi.rs:250-256` routes `0x05 | 0x08..=0x0F`
     to `domain2` and everything else to `domain1`. `scan.rs` produces 8-bit RGB
     per dot with full AA/divot/de-dither/gamma pipeline.
6. **`src/boot.rs` (`ENTRY`, `REGISTERS`, `CONTROL`, `DEVICES`):**
   - `boot::direct` assumes retail `Cic` and checks `header[0x3E]` / IPL3 via
     `Cic::recognise`. Aleck 64 direct boot needs `CIC-NUS-5101` handling once
     [U-6116](../../unknowns/U-6116-aleck64-cic-5101-checksum-and-challenge.md)
     is resolved; the hardware `REGISTERS`/`CONTROL`/`DEVICES` tables can be
     reused verbatim once verified.
7. **`src/save_table.rs`:**
   - Retail N64 `hash/n64.xml` table only. Aleck 64 save types live per-recipe
     in `top-arcade/src/romset/aleck64.rs` (ADR-0075 §3).
8. **`src/clock.rs`:**
   - `RCP_HZ = 62_500_000`, `CPU_HZ = 93_750_000`, `NTSC_VIDEO = (535_500_000, 11)`
     are reused as-is unless [U-6111](../../unknowns/U-6111-aleck64-clocks-and-rcp-revision.md)
     finds a board crystal difference.

### 3.2 `top-session/src/arcade/` and host gaps

1. **Dynamic VI frame timing and resolution (`top-session/src/arcade/mod.rs:155-184, 309-352`):**
   - Existing arcade drivers use fixed `DriverInfo::frames_at` / `next_frame`
     from `top-arcade/src/driver.rs:44-78`. On Aleck 64, the guest programs
     `VI_H_TOTAL`, `VI_V_TOTAL`, `VI_H_VIDEO`, `VI_V_VIDEO`, `VI_X_SCALE`, and
     `VI_Y_SCALE` dynamically, and can switch between 240p and 480i.
   - Coordinate with the Atomiswave/NAOMI ADR-0075 extension for driver-supplied
     field deadlines and variable active apertures under ADR-0063.
2. **Multiple persistent save devices (`top-session/src/arcade/mod.rs:38-59, 141-155`):**
   - `cabinet_save` currently selects only `nvram.first()`, and `SaveSet`
     handles `NVRAM` (decl 0), `EEPROM` (decl 1), and CPS-3's dedicated IDs
     (decls 2–4). Aleck 64 needs per-game cartridge EEPROM (4/16 Kbit) or SRAM
     (32 KiB) **distinct** from any motherboard NVRAM if [U-6122](../../unknowns/U-6122-aleck64-coin-counters-and-lockouts.md)
     confirms cabinet-scoped coin/bookkeeping RAM.
3. **Extended arcade inputs (`top-session/src/arcade/mod.rs:58-62, 200-204`):**
   - Currently exposes two ports (`JOYSTICK`, `WHEEL`). Aleck 64 needs:
     - Standard JAMMA / hybrid digital-analog arcade panel (stick X/Y + buttons)
     - Mahjong panel profile for `srmvs`, `hipai`, `hipai2` (and verify `mayjin3`)
     - DIP bank options (`DIPSW1`, `DIPSW2`) wired cleanly in `board_options`
       (instead of hard-coded `TEST_MODE`/`COINAGE` keys if game-specific).
4. **Rewind and state size:**
   - Like retail N64 (4 MiB or 8 MiB RDRAM + 0.5–1 MiB hidden 9th-bit plane +
     optional 4 MiB auxiliary SDRAM), Aleck 64 state blocks are large. Reuse
     `MemBlock` dirty-page tracking and gate default rewind policy on measured
     snapshot cost (as `CPS-3` does in `top-session/src/arcade/mod.rs:212-215`).
5. **Family debugger:**
   - No `crates/top-host-api/src/debug/family/arcade.rs` exists yet. When
     added, expose side-effect-free VR4300 PC, RSP/RDP status, VI line, PI/SI
     DMA, Joybus frame, DIP bank, and auxiliary SDRAM views via that family
     extension rather than adding methods to `Probe`.

## 4. Proposed dependency graph

```text
top-runtime, top-session, top-content -> top-systems (facade)
top-systems -> top-machine-arcade, top-machine-n64

top-machine-n64    -> top-core, top-n64, top-vr4300, top-rsp, top-rdp, top-joybus
top-machine-arcade -> top-core, top-arcade, top-arcade-aleck64

top-arcade-aleck64 (family) -> top-n64, top-vr4300, top-rsp, top-rdp, top-joybus, top-arcade
top-n64            (family) -> top-vr4300, top-rsp, top-rdp, top-joybus, top-bus, top-state
```

No machine-to-machine edge (`top-machine-arcade` never imports
`top-machine-n64`), no chip-to-chip edge, and no host types below `top-systems`.

## 5. Time, state identity, and savestate paths

- **Domain:** `DomainId::Arcade = 28` with `ClockRatio::new(267_750_000_000, 1)`
  (identical tick grid to retail NTSC N64 in `top-time/src/n64.rs:51-99`, so
  CPU = `2,856`, RCP = `4,284`, VI/AI = `5,500`, Joybus bit = `1,071,000`,
  48 kHz sample = `5,578,125`).
- **Machine tag:** existing `ARCD` at `[0, 0, 0, 0]` (`ARC0`: board ID, tick,
  DIP bank).
- **Proposed Aleck 64 sub-paths** (unique four-byte tags prefixed `AA6*`
  assigned at implementation, appended to `schemas/arcade.lock`; shared chips
  stay in `schemas/shared.lock`; extend
  `crates/top-systems/tests/standalone_ids/arcade.rs`):

| Path (trailing zeros omitted) | Contents |
|---|---|
| `0` | Existing `ARCD` / `ARC0` header |
| `1` | Aleck 64 schedule, tie revision, stop state, DIPSW1/DIPSW2 latches, coin meters/lockouts, board revision (E90/E92) |
| `2` | `top-vr4300` CPU state (`CPU_CHUNK`) |
| `3` | `top-n64` board state: RDRAM (with hidden 9th-bit plane), MI, RI, PI, SI, VI, AI, `Scan`, `Beam`, `Converter` |
| `4` | `top-rsp` core, timing, SP regs, DMEM, IMEM |
| `5` | `top-rdp` DP regs, `CommandBuffer`, `Pipeline`, TMEM |
| `6` | Aleck 64 PIF / `CIC-NUS-5101` state, joybus/JAMMA panel state |
| `7` | Cartridge slot: save chip state (`Chips`), persistent SRAM/EEPROM block |
| `8` | Optional E92 auxiliary CPU-only SDRAM (`MemBlock`, [U-6110](../../unknowns/U-6110-aleck64-rdram-sdram-population.md)) |
| `9` | Optional E90 *Magical Tetris Challenge* extra playfield video chip ([U-6125](../../unknowns/U-6125-aleck64-mtetris-extra-video-chip.md)) |

## 6. Milestones and acceptance criteria

| Stage | Scope | Exit criteria |
|---|---|---|
| **A0 — Research & unknowns** | Verify `U-6110`, `U-6115`, `U-6116`, `U-6120`, `U-6121` from PCB/primary sources; pin MAME commit for `aleck64.cpp` | Expected `CIC-NUS-5101` 48-bit checksum, RDRAM/SDRAM sizes, and I/O register map documented with citations |
| **A1 — `top-n64` parameterization** | Zero-churn `ProcessorBus` external-region hook + PIF/CIC profile hook | Retail `top-n64` and `top-machine-n64` tests and `schemas/n64.lock` witnesses unchanged |
| **A2 — `top-arcade-aleck64` & diagnostic ROM** | Family crate, `BoardId::Aleck64`, `AA6*` state layouts, `top-machine-arcade` arm, project-authored synthetic test ROM | Boots synthetic reset ROM on `DomainId::Arcade`, reads/writes auxiliary SDRAM (if fitted), DIPs, coins, VI scan-out, AI PCM; deterministic save/restore across mid-instruction/mid-DMA/mid-span cuts |
| **A3 — First E92 game (standard panel)** | `aleck64` PIF BIOS + `top-arcade/src/romset/aleck64.rs` recipes; bring up *Star Soldier: Vanishing Earth* (`starsldr`) or *Kuru Kuru Fever* (`kurufev`) | Cold boot with owner PIF ROM (and direct boot option), attract mode, coin insert, Start, playable controls, operator test/service menu, persistent high-score/settings across power cycle |
| **A4 — Remaining standard E92 titles** | `11beat`, `vivdolls`, `doncdoon`, `twrshaft`, `mayjin3` (once panel confirmed) | Same boot/control/save checks per title; verified save types per [U-6117](../../unknowns/U-6117-aleck64-cartridge-map-and-saves.md) |
| **A5 — Mahjong panels** | Implement [U-6123](../../unknowns/U-6123-aleck64-mahjong-panel-protocol.md) panel device & host mapping | `srmvs`, `hipai`, `hipai2` playable through full hand + service menu |
| **A6 — E90 *Magical Tetris Challenge*** | Specify and implement [U-6125](../../unknowns/U-6125-aleck64-mtetris-extra-video-chip.md) extra playfield video chip & compositor | `mtetrisc` renders playfield accurately with no black box; audio/video/save checks pass |
| **A7 — Play profile qualification (optional)** | Reuse retail N64 ADR-0059 §9 T/R/C schedule work once qualified | Passes all four ADR-0059 §9 checks + ADR-0076 disclosure on Aleck 64 |

## 7. Verification strategy

- **CI without external media:** Project-authored synthetic VR4300/RSP ROMs
  exercising `CIC-NUS-5101` handshake, PI DMA, external SDRAM accesses,
  DIP/coin/service edges, Joybus hybrid pad reports, VI 240p/480i changes, and
  AI stereo PCM. Verify `run(a); save; load; run(b) == run(a + b)` bit-for-bit
  and validate `schemas/arcade.lock` + `standalone_ids/arcade.rs`.
- **Owner media runs:** Run against owner-supplied `aleck64` PIF ROM and
  verified game sets (referenced by hash only, never committed). Report
  skipped media tests explicitly.
- **Clean-room check:** Record pinned reference commit revisions before
  implementation; run `tools/similarity_scan.py` after `top-arcade-aleck64`
  lands.
