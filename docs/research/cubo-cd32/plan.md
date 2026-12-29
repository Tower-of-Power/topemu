<!-- SPDX-License-Identifier: MPL-2.0 -->
# Cubo CD32 architecture and implementation plan

- **Date:** 2026-12-29
- **Proposed Arcade driver:** `cubo_cd32` under `Family::Arcade` / `System::Arcade`
  ([ADR-0075](../../adr/0075-arcade-family.md))
- **Hardware study:** [README.md](README.md) ·
  **Unknown range:** [`U-6270..U-6289`](../../unknowns/RANGES.md)
- **Audited baseline:** `main` at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`
  (paths and line numbers below refer to this revision under `crates/`).
- **Status:** planning document only. No board ID, chunk tag, crate, dependency,
  or driver code is allocated by this PR. All Cubo CD32 execution and
  compatibility claims remain **unverified**.

## Shortest route to first boot

Cubo CD32 is **physically** a retail Amiga CD32 plus an external 182-pin
expansion board and JAMMA adapter. Unlike Atomiswave or NAOMI (which change RAM
sizes, boot flash, and cartridge storage), Cubo CD32 uses the **exact** retail
CD32 core (`2 MiB` Chip RAM, `512 KiB` Kickstart + `512 KiB` Extended ROM,
Akiko, Alice, Lisa, Paula, two 8520 CIAs, 68EC020).

That means **two retail CD32 blockers dominate the critical path**, not the
Cubo arcade adapter:

1. **Akiko CD-ROM host interface (`top-akiko` K-4..K-10):** currently only
   register constants (`crates/top-akiko/src/cd.rs`), the chunky-to-planar
   converter, and the AT24C08-class I²C EEPROM exist. No Cubo disc can boot
   until Akiko serves CD commands, ring buffers, sector DMA, subcode, and CD-DA.
2. **Kernel-free CD32 board extraction + CHD CD-ROM streaming:** the live CD32
   slot loop, bus decode, and chip assembly currently sit inside
   `crates/top-machine-cd32/` (`layer = "machine"`), which
   `top-machine-arcade` (`layer = "machine"`) is **forbidden** to import under
   `tools/arch_lint.py`. Extracting the kernel-free board assembly into
   `top-cd32` lets both `top-machine-cd32` and `top-machine-arcade` share one
   implementation with zero duplication.

## 1. Architecture decisions

| # | Proposal | Rationale / rejected alternative |
| --- | --- | --- |
| D1 | Register `BoardId::CuboCd32` (key `cubo_cd32`) inside `Family::Arcade` / `System::Arcade` ([ADR-0075](../../adr/0075-arcade-family.md)). | Commercial Cubo discs are arcade cabinets. Retail CD32 discs stay in `System::Cd32`. |
| D2 | Extract the kernel-free CD32 board (`Machine`, `bus`, `slot`, Akiko/Paula/CIA/Alice/Lisa wiring) out of `top-machine-cd32` into `top-cd32` (or a sibling shared `family` crate) before wiring `cubo_cd32`. | `tools/arch_lint.py` explicitly forbids machine-to-machine edges (`top-machine-arcade` cannot depend on `top-machine-cd32`). Duplicating the CD32 slot loop inside `top-machine-arcade` would drift immediately from retail CD32 fixes. |
| D3 | Place Cubo-specific arcade hardware (expansion board decode, DIP bank, JAMMA/DE-9 adapter, PIC security MCU interface, extra NVRAM/RTC, MicroTouch serial endpoint, hopper/coin-output latches) in a new `layer = "family"` crate `crates/top-arcade-cubo` declaring `contains = ["top-cd32"]` (or joined beside `top-cd32` inside `top-machine-arcade`). | Mirrors `top-arcade-cps1`/`cps2`/`cps3`/`model1`/`system32` and honours `tools/arch_lint.py`'s physical containment rule: Cubo literally contains a retail CD32. |
| D4 | Run `cubo_cd32` on `DomainId::Arcade = 28` with `ClockRatio::new(401_310_000_000, 1)` (the exact ADR-0057 §2 grid). | Preserves exact integer ticks for PAL (`14,143`), NTSC (`14,014`), 44.1 kHz CD-DA (`9,100,000`), 75/150 Hz sectors, and 48 kHz host audio without touching `DomainId::Cd32 = 24` or coupling Arcade identity to retail CD32. |
| D5 | Require real retail CD32 firmware (Kickstart 3.1 r40.60 + Extended ROM r40.60, or a verified Cubo revision once `U-6271` is settled) via `top-arcade` `bios_sets`. No HLE `cd.device` or boot shortcuts. | Keeps Akiko and the real boot/trademark flow (`U-4920`) honest under [VISION.md](../../VISION.md) and [FAST-PATHS.md](../../process/FAST-PATHS.md). |
| D6 | Model PIC security, MicroTouch serial touchscreen, extra NVRAM, and RTC as real, typed devices behind explicit board-revision flags in the set recipe. Never patch out security checks or synthesize touch coordinates into RAM. | Matches clean-room and exact-first principles; keeps base-adapter vs expanded-board titles strictly separated (`U-6285`–`U-6287`). |
| D7 | Reuse `top-content/src/disc/chd.rs` (compressed CHD v5 `CHT2`) for CD-ROM disc streaming instead of duplicating codecs in `top-core` or `top-disc`. | `top-disc/src/chd.rs` currently handles uncompressed GD-ROM (`CHGD`) only; `top-content` already wraps `chd = "0.4.0"` with `want_subcode`, `want_raw_data_sector`, and `verify_block_crc`. |
| D8 | Offer **Exact** only at launch. Any Play optimization (such as lazy Lisa spans from CD32 plan D5) lands only after Exact matches retail CD32 witnesses and Cubo titles. | Follows [FAST-PATHS.md](../../process/FAST-PATHS.md) and ADR-0076. |

## 2. TopEmu crate reuse audit

Audited against `main` at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`.

### 2.1 Existing crate-by-crate audit

| Crate / module | Status on `main` (file:line) | Reuse for Cubo CD32 | Gaps / required changes |
| --- | --- | --- | --- |
| **`top-m68020`** (`layer = "chip"`) | `src/lib.rs:1-134`, `src/cpu.rs:1-60`: MC68EC020 with 24-bit bus, 256-byte I-cache, dynamic bus sizing, resumable continuation (`run_with_ipl`, `complete_waiting_transfer`, `autovector_interrupt`, `reject_breakpoint`), `rmw_locked`, disassembler. | **Direct reuse, zero Cubo edits.** | Inherited retail gaps: general bus faults (C-17), published timing tables (C-21, `U-4908`, `U-4971..U-4975`). |
| **`top-aga`** (`layer = "chip"`) | `src/lib.rs:1-90`, `alice.rs`, `lisa/chip.rs`: Alice (8374) + Lisa (4203), shared register map, beam counters, DMA slot allocator, Copper, Blitter, bit-plane/sprite shifters, 24-bit palette, HAM6/HAM8/EHB. | **Direct reuse, zero Cubo edits.** (Not explicitly named in prompt scope list, but mandatory companion to `top-paula` and `top-cd32`.) | Inherited retail unknowns (`U-4901`, `U-4902`, `U-4909`, `U-4962`, `U-4967`, `U-4968`, `U-4993`, `U-4994`, `U-4996`). |
| **`top-paula`** (`layer = "chip"`) | `src/lib.rs:1-504`, `src/audio.rs`, `src/disk.rs`, `src/pot.rs:1-161`, `src/serial.rs:1-239`. | **Direct reuse.** `pot.rs` drives `POTGO`/`POT0DAT`/`POT1DAT` needed by pad/adapter inputs. **`serial.rs` already implements `SERDAT`/`SERPER`/`SERDATR` UART** — directly reusable if MicroTouch connects to the AUX serial port (`U-6283`). | `U-4906` (audio filter/mixing), `U-4966` (pot charge timing), `U-4990` (audio timing), `U-4991` (UART interrupt timing / missing stop bits). |
| **`top-cia8520`** (`layer = "chip"`) | `src/lib.rs:1-100`, `src/access.rs`, `src/run.rs`: two 8520 CIAs with ports, timers, TOD event counter, serial shift register, E-clock sync. | **Direct reuse.** | Inherited `U-4904`, `U-4961`, `U-4964`. |
| **`top-akiko`** (`layer = "chip"`) | `src/lib.rs:1-406`, `src/cd.rs:1-118`, `src/eeprom.rs`: ID register (`$C0CACAFE`), C2P converter, I²C lines, 24C08-class 1 KiB EEPROM, **CD register/command constants only**. | **Reuse C2P + EEPROM; must complete CD engine.** | **Primary blocker:** Akiko CD command/response rings, sector DMA slots, subcode buffers, drive state machine, and CD-DA path (`top-akiko` tickets K-4..K-10, `U-4903`, `U-4910..U-4912`, `U-4963`) are **not yet implemented**. |
| **`top-cd32`** (`layer = "family"`) | `Cargo.toml:1-20` (deps: `top-aga`, `top-paula`, `top-state`; `top-arch.deps` already lists `top-aga`, `top-akiko`, `top-cia8520`, `top-disc`, `top-m68020`, `top-mpeg1`, `top-paula`), `src/lib.rs:1-144`, `src/map.rs:1-102`, `src/pad.rs:1-80`, `src/mouse.rs`, `src/port.rs:1-285`, `src/ram.rs:1-70`. | **Direct reuse of `map`, `ram`, `pad`, `mouse`, `port`, `firmware`.** Expansion bay hook is **needed** in `map.rs` (`Region::Expansion`, `Region::Autoconfig`, `Region::DiagnosticRom` currently marked unanswered at `map.rs:36-46`). | **Extract target:** move the kernel-free `Machine` / `bus` / `slot` core from `top-machine-cd32` here (with an optional expansion-bus callback/hook parameter so Cubo attaches `$200000..$9FFFFF`, `$E80000..$EFFFFF`, `$F00000..$F7FFFF`, JAMMA port overrides, serial endpoint, and Akiko drive events cleanly). |
| **`top-machine-cd32`** (`layer = "machine"`) | `Cargo.toml:1-28`, `src/lib.rs:1-134`, `src/machine.rs:1-414`, `src/bus.rs:1-345`, `src/slot.rs:1-263`, `src/state.rs:1-420`, `src/run.rs:1-310`, `src/video.rs:1-239`. | **Cannot be imported by `top-machine-arcade`** (`tools/arch_lint.py` forbids machine→machine edges). Reuse by **extracting** `machine.rs` core, `bus.rs`, `slot.rs`, and `video.rs` capture logic into `top-cd32`, keeping `top-machine-cd32` as a thin `Composition` wrapper over `DomainId::Cd32`. | Also still missing on `main`: sound output (M-8), Akiko CD drive runtime (K-4..K-10), expansion connector (B-8), keyboard (B-7), Play profile (M-11). |
| **`top-arcade`** (`layer = "family"`) | `Cargo.toml:1-20`, `src/driver.rs:1-154`, `src/romset.rs:1-160`, `src/cabinet.rs:1-128`, `src/nvram.rs:1-18`. | **Direct reuse** of `DriverInfo`, `GameDef`, `DriverRegistry`, `RomSetDef`, `ChdEntry`/`ChdKind::CdRom`, `DipBank`, `CabinetInput`. | Append `BoardId::CuboCd32` (next free ID after `Model1 = 7`; coordinate with concurrent arcade PRs!). Add `top-arcade/src/romset/cubo_cd32.rs`. Extend `NvramKind` (e.g. `Eeprom24c08` or reuse `BatterySram` + distinct `NvramDecl` entries) for Akiko 1 KiB EEPROM + optional expansion NVRAM/RTC (`U-6276`, `U-6277`). |
| **`top-machine-arcade`** (`layer = "machine"`) | `Cargo.toml:1-28`, `src/drivers/mod.rs:1-248`, `src/run.rs:1-260`, `src/state.rs:1-150`. | **Reuse** `Arcade` composition (`DomainId::Arcade = 28`), `ArcadeMachine` closed enum, `REGISTRY`, `DriverConfig`, `Parameters`, `Sink`. | Add `drivers/cubo_cd32.rs`, `ArcadeMachine::CuboCd32`, `DriverConfig::CuboCd32`, multi-save constructor (following `from_cps3` at `run.rs:124-137`), CD disc attachment, and **variable-period / field-based video handoff** (CD32/AGA emits per-line mixed lores/hires/shres & interlace under ADR-0063, not fixed single-width rasters like `cps1`..`model1`). |
| **`top-session/src/arcade`** | `mod.rs:1-200`, `devices.rs:1-100`, `debug.rs`, `state.rs`. | **Reuse** `ArcadeSession`, `ARCADE_P1`/`P2`/`CABINET`, `board_options`, `dip_options`, `SaveSet` multi-save pattern (`CPS3_EEPROM`/`CPS3_FRAM`/`CPS3_SIMMS` at `mod.rs:41-59`). | Currently: (1) `PCM_RATE` is hard-wired to `test_board::RATE` (`mod.rs:62`) — must support per-driver 44.1 kHz / 48 kHz output; (2) `Output` uses a fixed raster `width × height` — must integrate `top-session/src/cd32.rs` `CellGrid` / ADR-0063 field presentation (`MAX_WIDTH = 1280`, interlace bob); (3) `cabinet_save` only returns `nvram.first()` (`mod.rs:48-59`) — extend for Akiko 1 KiB EEPROM + expansion NVRAM + RTC; (4) `devices.rs` lacks a pointer/touchscreen `DeviceControls` descriptor for *Eldorado* (`U-6283`). |
| **`top-content/src/disc/chd.rs`** & **`top-content/src/arcade/mod.rs`** & **`top-disc/src/chd.rs`** | `top-content/src/disc/chd.rs:1-120` (compressed CHD v5 `CHT2`, `cdlz`/`cdzl`/`cdfl`/`cdzs`); `top-content/src/arcade/mod.rs:1-120` (CHD header SHA-1 discovery only); `top-disc/src/chd.rs:1-120` (uncompressed GD-ROM `CHGD` only). | **Reuse `top-content/src/disc/chd.rs`** to stream compressed CD-ROM CHD v5 tracks (with `SUBCODE` / `MODE1_RAW` / `AUDIO` normalization) into the Arcade session's CD drive feed. | Wire Arcade CHD path resolution (`top-content/src/arcade/mod.rs`) to open a streaming `CdDisc` source for `ChdKind::CdRom` sets (also shared with future CPS-3/CD-based arcade boards), keeping `top-core` free of the `chd` crate. |
| **`top-runtime/src/family/arcade.rs`** | `src/family/arcade.rs:1-120`. | **Reuse** Arcade launch & `SaveDecl` framework (modeled on `arcade/cps3.rs`). | Add `SaveDecl` entries for Akiko I²C EEPROM (1,024 B, erased `0xFF`), optional expansion NVRAM (`U-6276`), optional RTC (`U-6277`), and firmware `bios_sets` lookup for CD32 Kickstart + Extended ROM. |
| **`top-time/src/arcade.rs`** & **`top-time/src/cd32.rs`** | `arcade.rs:1-68` (`DomainId::Arcade = 28`, `ClockRatio`); `cd32.rs:1-100` (`DomainId::Cd32 = 24`, `401,310,000,000 Hz`). | **Reuse `ClockRatio` / `ArcadeTimebase`.** Reuse the numeric tick constants from `Cd32Timebase` (factor PAL `14,143`, NTSC `14,014`, colour clock `8×`, E clock `40×`, CD sample `9,100,000`, sector `5,350,800,000` / `2,675,400,000`, host sample `8,360,625`). | Keep `DomainId::Arcade` strictly separate from `DomainId::Cd32` (ADR-0075 §2). |

### 2.2 Target dependency graph (arch-lint compliant)

Per `tools/arch_lint.py:8-22,706-745`, `layer = "family"` crates may list
foundation crates, libraries, chips, `top-audio`, and physically contained
families via `contains = [...]`. `layer = "machine"` crates may list `top-core`,
foundation, libraries, chips, families, `os` crates, and `top-audio`, **never
other machine crates**.

```text
top-runtime, top-session, top-content -> top-systems (facade)
top-systems -> top-machine-cd32, top-machine-arcade

top-machine-cd32   -> top-core, top-cd32, top-aga, top-akiko,
                      top-cia8520, top-m68020, top-paula, top-bus, top-disc
top-machine-arcade -> top-core, top-arcade, top-arcade-cubo, top-cd32,
                      top-aga, top-akiko, top-cia8520, top-m68020, top-paula,
                      top-disc, (existing arcade board families...)

top-arcade-cubo (family, contains = ["top-cd32"])
                   -> top-cd32, top-aga, top-paula, top-cia8520, top-akiko,
                      top-m68020, top-state, top-time
top-cd32 (family)  -> top-aga, top-akiko, top-cia8520, top-m68020, top-paula,
                      top-disc, top-state, top-time
```

- Zero machine-to-machine edges.
- Zero chip-to-chip edges.
- Zero `chd` or filesystem paths below `top-content` / `top-runtime`.
- Single implementation of the CD32 bus decode, slot loop, and Akiko/Paula/CIA/Alice/Lisa wiring shared by both retail CD32 and Cubo CD32.
- Note: `top-cd32/Cargo.toml` already anticipates `["top-aga", "top-akiko", "top-cia8520", "top-disc", "top-m68020", "top-mpeg1", "top-paula"]` in `[package.metadata.top-arch].deps`!

### 2.3 Extraction plan from `top-machine-cd32` to `top-cd32`

Before writing `top-arcade-cubo`:

1. Freeze existing `top-machine-cd32` tests (`bus_tests.rs`, `slot_tests.rs`,
   `state_tests.rs`, `video_tests.rs`, `run_tests.rs`) and `standalone_ids/cd32.rs`
   bytes as regression witnesses.
2. Move `Board`, `Akiko`, `SaveChip`, `AdapterAccess`, `bus::*`, and `slot::*`
   into `crates/top-cd32/src/board/`, parameterized by a small static
   `Expansion` trait (no `dyn`, zero-cost `()` impl for retail CD32) with hooks:
   - `decode_expansion(addr, write)` for `$200000..$9FFFFF`, `$E80000..$EFFFFF`,
     `$F00000..$F7FFFF` (defaults to `UNANSWERED`).
   - `port_override(port, held, cia)` for JAMMA/adapter input bridging.
   - `serial_rx_tx(paula_serial)` for MicroTouch or external serial devices.
   - `step_tick(tick, line)` for PIC timeout timers, hopper sensors, and RTC.
3. Keep `top-machine-cd32` owning the kernel `Composition` (`DomainId::Cd32`),
   `CD32` state envelope, `schemas/cd32.lock` tags, and retail session glue.
   Verify **zero** byte change to `schemas/cd32.lock` and existing CD32 state
   digests.

## 3. Timebase, savestate identity, and ADR-0075 integration

### 3.1 Timebase

- Domain: `DomainId::Arcade = 28` (`top-time/src/arcade.rs`).
- Driver clock ratio: `ClockRatio::new(401_310_000_000, 1)` (matching ADR-0057 §2).
- Exact per-step intervals (assuming PAL until `U-6270` confirms any NTSC units):
  - PAL crystal / shres dot: `14,143` ticks (`+0.28 ppm` vs nominal `28,375,160 Hz`)
  - PAL 68EC020 clock: `28,286` ticks (`X / 2`)
  - PAL colour clock (`CCK`, one slot step): `113,144` ticks (`X / 8`)
  - PAL CIA E clock: `565,720` ticks (`X / 40`)
  - CD-DA sample (44.1 kHz): `9,100,000` ticks
  - CD sector (1× / 2×): `5,350,800,000` / `2,675,400,000` ticks
  - Host PCM (48 kHz): `8,360,625` ticks
- Exclusive Arcade cut semantics: run colour-clock steps strictly before
  `target`, matching `top-machine-cd32/src/machine.rs:367-379`.

### 3.2 Savestate instance paths and schema locks (proposed)

At implementation time, append new Cubo chunks to `schemas/arcade.lock` and
shared CD32 chips (already tracked per ADR-0057 §3 in `schemas/shared.lock`:
`M020`, `ALIC`, `LISA`, `PAUL`, `C852`) to `schemas/shared.lock`. Unique
4-byte tags using an Arcade prefix (e.g. `AC3*`, assigned at merge to avoid
collisions with concurrent arcade PRs):

| Path (trailing zeros omitted) | Unit | Lock file |
| --- | --- | --- |
| `[0]` | Existing `ARCD` / `ARC0` header (board ID, tick, DIP bank) | `schemas/arcade.lock` |
| `[1]` | Retail CD32 board scalars + 2 MiB Chip RAM (`MemClass::Volatile`) | `schemas/arcade.lock` |
| `[2]` | 68EC020 (`M020`) | `schemas/shared.lock` |
| `[3]` | Alice (`ALIC`) | `schemas/shared.lock` |
| `[4]` | Lisa (`LISA`) | `schemas/shared.lock` |
| `[5]` | Paula (`PAUL`) | `schemas/shared.lock` |
| `[6, 1]` / `[6, 2]` | CIA-A / CIA-B (`C852`) | `schemas/shared.lock` |
| `[7]` / `[7, 1]` / `[7, 2]` | Akiko + CD drive state + 1 KiB AT24C08 EEPROM (`MemClass::Durable`) | `schemas/arcade.lock` |
| `[8, 1]` / `[8, 2]` | DE-9 adapter / controller ports | `schemas/arcade.lock` |
| `[9]` | Cubo expansion board: DIPs, coin/meter/hopper latches, extra NVRAM (`Durable`), RTC | `schemas/arcade.lock` |
| `[10]` | PIC security microcontroller state (when fitted) | `schemas/arcade.lock` |
| `[11]` | MicroTouch serial touchscreen state (when fitted) | `schemas/arcade.lock` |

Fingerprint binds: `MACHINE_TAG`, `BoardId::CuboCd32`, driver epoch, clock
ratio, `ARCADE` resource table, DIP bank(s), board revision profile, firmware
ROM digests (Kickstart + Extended ROM), CHD canonical disc digest, and PIC/dongle
presence flag. Mutable saves (AT24C08 EEPROM, expansion NVRAM, RTC) stay in
mutable state and never enter the fingerprint.

### 3.3 Sets, firmware, saves, and controls

- **ROM set recipes (`top-arcade/src/romset/cubo_cd32.rs`):**
  - Shared `bios_sets` entry for retail CD32 Kickstart 3.1 r40.60 + Extended ROM
    r40.60 (pending `U-6271` confirmation of any Cubo-specific BIOS revision).
  - One `ChdEntry { kind: ChdKind::CdRom, .. }` per title disc.
  - Per-title hardware capability flags (revision, PIC requirement, MicroTouch
    touchscreen, extra NVRAM/RTC, hopper) — never keyed by title string in the
    emulation loop.
  - Zero ROM, BIOS, CHD, or PIC binaries committed to git.
- **Persistent saves (ADR-0070):**
  - Retail Akiko I²C EEPROM: `1,024` bytes (`erased: 0xFF`), cabinet-scoped
    under `saves/arcade/cubo_cd32/` (or per-set by default).
  - Optional expansion NVRAM and RTC (`U-6276`, `U-6277`): separate `SaveDecl`
    slots following `top-runtime/src/family/arcade/cps3.rs`.
- **Controls (`top-session/src/arcade/devices.rs`):**
  - Reuse `ARCADE_P1`, `ARCADE_P2`, and `ARCADE_CABINET` (mapping Coin 1/2,
    Start 1/2, Service, Test, Tilt, directions, and action buttons per `U-6280`).
  - Add a normalized absolute pointer / touch `DeviceControls` descriptor for
    MicroTouch titles (*Eldorado*, `U-6283`).
- **Debugger & localization:**
  - Any Cubo-specific inspection (PIC handshake trace, expansion registers,
    MicroTouch UART frames, hopper/coin latches) belongs in
    `crates/top-host-api/src/debug/family/arcade.rs`, reusing the retail CD32
    68020/Copper/DMA/Akiko views where available.
  - Player-facing strings go in `locales/<lang>/arcade.ftl`, followed by
    `tools/i18n/sync.py lock` and `lint`.

## 4. Phased milestones and exit criteria

```text
CD32 K-4..K-10 (Akiko CD) + M-8 (Paula/CD-DA audio)
        +
P0 (extract top-cd32 board) ──► P1 (Cubo skeleton + retail boot)
                                        │
        U-6275..U-6280 settled ─────────┼──► P2 (base JAMMA + coin/service + CHD stream)
                                        │           │
        U-6276..U-6278, U-6285..U-6286 ─┼───────────┼──► P3 (DIPs, NVRAM, RTC, PIC)
                                        │           │           │
        U-6283 (MicroTouch) ────────────┼───────────┼───────────┼──► P4 (touchscreen)
        U-6282 (hopper/payout) ─────────┘           └───────────┴──► P5 (hopper & full matrix)
```

| Stage | Scope | Exit criteria (no title-keyed hacks) |
| --- | --- | --- |
| **P0 — Shared board extraction** | Extract kernel-free `Machine`/`bus`/`slot` into `top-cd32` with static `Expansion` hook. | Retail `top-machine-cd32` witnesses and `schemas/cd32.lock` unchanged; `arch_lint.py` green; zero duplication. |
| **P1 — Retail CD32 prerequisites + Arcade shell** | Finish `top-akiko` CD drive (K-4..K-10), `top-machine-cd32` audio (M-8), CHD v5 CD-ROM streaming in `top-content`, `BoardId::CuboCd32` skeleton, `top-session/src/arcade` ADR-0063 field output adapter. | Project-authored synthetic CD32 test disc boots via Kickstart 3.1 + Extended ROM inside `top-machine-arcade` with video + stereo audio; save/restore matches uninterrupted run. |
| **P2 — Base JAMMA adapter & first titles** | Implement confirmed port/coin/service mapping (`U-6272`, `U-6280`) and DIP defaults (`U-6278`). | *Candy Puzzle* (`cndypuzl`), *Harem Challenge* (`haremchl`), and *Laser Quiz* (`lsrquiz`) boot from owner-supplied CHD + BIOS, accept Coin 1/Start/controls, enter service mode, and run deterministically. |
| **P3 — Expanded board (NVRAM, RTC, PIC)** | Implement expansion decode (`U-6275`), extra NVRAM (`U-6276`), RTC (`U-6277`), and clean-room PIC device (`U-6285`, `U-6286`). | Protected/expanded titles (*Magic Number*, *Magic Premium*, *Odeon Twister 2*) pass startup checks without patches, persist bookkeeping across cold boots, and fail cleanly when the required security device is absent. |
| **P4 — Serial touchscreen (MicroTouch)** | Wire MicroTouch controller to the confirmed UART (`U-6283`), add pointer `DeviceControls` in `top-session/src/arcade`. | *Eldorado* (`eldorado`) receives framed serial touch packets, calibrates cleanly, and persists calibration. |
| **P5 — Hopper/payout & verification** | Complete coin meters/lockouts (`U-6281`), hopper/ticket outputs (`U-6282`), confirm *Croupier* attribution (`U-6287`), and publish measured performance. | Full revision matrix verified, deterministic replay across cuts (including inside Akiko DMA, CIA E-clock waits, and serial UART transfers), all skipped media runs explicitly reported. |

## 5. Risks and open blockers

1. **Akiko CD engine is not implemented yet (`top-akiko` K-4..K-10).** Nothing
   on Cubo CD32 can boot until retail CD32 boots discs. *Mitigation:* track
   K-4..K-10 directly under retail CD32 epic #2967; do not fork Akiko inside
   `top-arcade-cubo`.
2. **Incomplete Cubo hardware specification (`U-6275..U-6287`).** Public
   summaries confirm *what* exists (182-pin expansion, JAMMA, DIPs, NVRAM, RTC,
   MicroTouch, PIC) but not exact addresses, part numbers, or pinouts.
   *Mitigation:* run a dedicated research ticket (inspecting PCB photos and
   pinned `mame`/`WinUAE` revisions in `docs/research/cd32/references.md`) to
   close `U-6275..U-6286` before writing P2–P4 code.
3. **CHD v5 compressed CD-ROM streaming gap in Arcade.** `top-content/src/arcade`
   currently checks CHD header SHA-1 only. *Mitigation:* expose the existing
   `top-content/src/disc/chd.rs` reader to Arcade sessions so all CD-based
   arcade boards benefit.
4. **Fixed-width video & hard-coded audio assumptions in `top-session/src/arcade`.**
   *Mitigation:* adopt `top-session/src/cd32.rs`'s ADR-0063 field/CellGrid path
   and per-driver PCM rate selection in P1.
5. **Performance.** Per-colour-clock 68EC020 + AGA arbitration is heavy (retail
   CD32 plan risk #4). *Mitigation:* establish Exact baseline measurements
   first, then apply proved/accepted Play optimizations jointly to both retail
   CD32 and Cubo CD32.
6. **Concurrent `BoardId` allocation.** Multiple Arcade research PRs are in
   flight simultaneously. Assign `BoardId::CuboCd32` numerically only in the
   implementation PR after rebasing on `main`.

## 6. Verification rules

- **CI without external media:** synthetic CD32 test discs, synthetic expansion
  register probes, synthetic PIC/MicroTouch protocol loopbacks, save/restore
  determinism across E-clock, DMA, UART, and interrupt boundaries, and
  `standalone_ids/arcade.rs` + `standalone_ids/cd32.rs` witnesses.
- **No media in repo:** never commit Kickstart, Extended ROM, Cubo CHDs, PIC
  dumps, or captures containing copyrighted game assets. Refer to media by
  hash only.
- **Single-source tests labelled:** any test derived solely from MAME or
  WinUAE behaviour is tagged `single-source` per
  [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md).
- **Exact first:** no HLE BIOS, no PIC bypass patches, no coin-on-first-read
  hacks, and no title-keyed branches in the simulation loop.
