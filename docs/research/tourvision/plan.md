<!-- SPDX-License-Identifier: MPL-2.0 -->
# TourVisión implementation plan and crate reuse audit

- 2026-12-29 · Arcade drivers `tourvision` (V4) and `tourvision_v1` (V1) · [hardware study](README.md)
- [U-6250..U-6269](../../unknowns/RANGES.md) · Audited against commit `2e19e69f4` under `crates/`.
- This plan allocates no `BoardId` numeric value, save tag, dependency edge, or `Cargo.toml` edit. All TourVisión execution and performance claims remain **unverified**.

**Shortest route.** TourVisión is a remarkably clean reuse test for TopEmu's PC Engine silicon crates: `top-huc6280`, `top-huc6270`, `top-hucpsg`, and `top-cart::pce` can be reused directly without touching retail `top-core::pce` console internals. The **only new silicon crates required** are the management controller (`top-i8085` for the Intel/NEC `D8085AHC` and `top-i8155` for the `D8155HC` RAM/IO/timer), plus one new family crate (`top-arcade-tourvision`) to hold the grid-independent PC Engine subset, four-slot HuCard switcher, Game ID latches, shift-register display driver, and V4/V1 wiring. `top-pce` itself is coupled to `top_time::PceTimebase`, so either TourVisión wraps the pure chip crates directly or `top-pce`'s board-agnostic video/sound helpers are parameterized by clock grid first.

## 1. Decisions and ownership

| # | Proposal | Reason |
|---|---|---|
| D1 | Append `BoardId::Tourvision` (key `tourvision`) and later `BoardId::TourvisionV1` (key `tourvision_v1`) under `Family::Arcade`. | [ADR-0075 §§1–3](../../adr/0075-arcade-family.md) owns library, dispatch, time, identity, and set lookup. |
| D2 | Create chip crates `top-i8085` and `top-i8155` (layer `chip`, no cross-chip deps) and family crate `top-arcade-tourvision` (layer `family`). | Both `D8085AHC` and `D8155HC` are reusable across other arcade boards and vintage computers. |
| D3 | Reuse `top-huc6280`, `top-huc6270`, `top-hucpsg`, and `top-cart::pce` directly. Do **not** depend on `top-core` or embed `top-core::pce::Pce`. | ADR-0075 forbids machine-to-machine edges and keeps `top-machine-arcade` cleanly layered over family crates. |
| D4 | Run the real 32 KiB `D8085AHC` BIOS from reset (`V4-60` default). No host-side startup-macro HLE, title hacks, or bypassed coin timers. | The BIOS drives game selection, start macros, lockouts, bonus-time scoring, and battery RAM validation ([study §§3–4](README.md#3-management-cpu-d8085ahc-and-memory-map)). |
| D5 | Keep `DomainId::Arcade = 28` with a board-local `ClockRatio`. Provisional grid uses NTSC retail `XT2` + `XT1 = 6.144 MHz` until [U-6250](../../unknowns/U-6250-tourvision-xt2-clock.md) measures real hardware. | Avoids altering retail `DomainId::Pce` while keeping exact integer edges for both crystals and 48 kHz audio. |

Follow [CONTRIBUTING](../../../CONTRIBUTING.md) and [clean-room policy](../../process/CLEAN-ROOM.md). Every new chip/driver crate opens with a rustdoc module header (`//!`) covering register map, numbered quirks, confidence levels, unknowns, and pinned citations.

## 2. TopEmu crate reuse audit

Audited at commit `2e19e69f4`. Every file path and line range below was read directly from the workspace.

### 2.1. Existing PC Engine crates

| Crate / files | Reuse verdict | Evidence & required boundary |
|---|---|---|
| [`top-huc6280`](../../../crates/top-huc6280/Cargo.toml) (`src/lib.rs:1–120`, `src/bus.rs:1–100`) | **Direct reuse (no changes)** | Pure `chip` crate; depends only on `top-state`. Exposes `Bus` trait (`advance`, `lines`, `read`, `write`, `fixed_wait`, `contend`, `observe`) and `Speed` with zero `top-time` dependency. Supports both `HuC6280` and `HuC6280A`. TourVisión supplies its own `Bus` mapping 1 MiB slot ROM, 8 KiB WRAM, VDC, VCE, PSG, and muxed controller port. |
| [`top-huc6270`](../../../crates/top-huc6270/Cargo.toml) (`src/lib.rs:1–120`, `src/vce.rs:1–100`) | **Direct reuse (no changes)** | Pure `chip` crate; depends only on `top-state`. Contains `Vdc` (`HuC6270`), `Vce` (`HuC6260`/`A`), and `Vpc` (`HuC6202`, unused on TourVisión). Configurable `VramGeometry` (64 KiB for PCE). Zero `top-time` coupling. |
| [`top-hucpsg`](../../../crates/top-hucpsg/Cargo.toml) (`src/lib.rs:1–120`, `src/chip.rs:700`) | **Direct reuse (no changes)** | Pure `chip` crate (`top-state`, `top-time`). Only reference to `top_time` is an unused `_cut: top_time::Time` parameter in `chip.rs:700`. Supports both `Revision::HuC6280` and `Revision::HuC6280A` (see [U-6264](../../unknowns/U-6264-tourvision-huc6280-revision.md)). |
| [`top-cart/src/pce`](../../../crates/top-cart/src/pce/mod.rs) (`mod.rs:200–275`, `card/mod.rs:1–200`, `image.rs:1–200`) | **Direct reuse (check 512 KiB flat)** | Layer `chip`. `CardPlan::new` and `SlotCard::new` handle 128 KiB, 256 KiB, 384 KiB, 512 KiB (`Mapper::Linear` split and `Mapper::LinearFlat512` flat), and 768 KiB (`raiden`). Four `SlotCard` instances fit the 4-slot switcher cleanly. `image.rs` strips copier headers and normalizes bit order (not needed for verified MAME dumps, useful for user HuCards). Confirm 512 KiB flat vs split in [U-6260](../../unknowns/U-6260-tourvision-cart-mirroring.md). |
| [`top-audio/src/pce.rs`](../../../crates/top-audio/src/pce.rs) (`pce.rs:1–100`) | **Reuse after parameterizing tick constants** | Hardcodes `PAIR_TICKS = 551_250` and `MASTER_TICKS = 1_232` for `PceTimebase` (`26_460_000_000` Hz). On TourVisión's `ArcadeTimebase` (`1_693_440_000_000` Hz provisional, or `524_163_072_000` Hz if `XT2 = 21.32825 MHz`), either scale ticks into `PceTimebase` units inside `top-arcade-tourvision` (works for provisional NTSC `XT2` since `1_693_440_000_000 = 64 × 26_460_000_000`!) or parameterize `PceMixer` over `(pair_ticks, master_ticks)` so arbitrary `XT2` works cleanly. Also apply `Port B bit 4` audio mute gate after the mixer. |
| [`top-pce`](../../../crates/top-pce/Cargo.toml) (`src/clock.rs:1–17`, `src/sound.rs:24`, `src/video/mod.rs:14`, `src/video/single.rs:14`, `src/decode.rs:1–82`, `src/input/pad.rs:1–62`, `src/input/port.rs:1–160`) | **Selective reuse; coupled to `PceTimebase`** | **Key audit finding:** 7 production modules (`clock.rs`, `sound.rs`, `video/mod.rs`, `video/single.rs`, `input/mouse.rs`, `cd/{adpcm,playback,transport}.rs`, `ld/player.rs`) plus `error.rs` hardcode `top_time::PceTimebase as Grid`. `top-pce/Cargo.toml` also drags in `top-disc`, `top-laseractive`, and `top-bus` (CD/LD/observation overhead irrelevant to TourVisión). `decode::Target` and `input::pad` logic are small and clock-free. **Recommendation:** Do not depend on `top-pce` directly from `top-arcade-tourvision` unless the clock-free single-VDC video/PSG adapters are split out or parameterized; otherwise assemble `top-huc6280` + `top-huc6270` + `top-hucpsg` + `top-cart::pce` directly inside `top-arcade-tourvision`. |
| [`top-core/src/pce`](../../../crates/top-core/src/pce/board.rs) (`board.rs:480–620`, `decode.rs:1–112`, `cpu_bus.rs:1–120`, `run.rs:1–120`) | **Do not reuse directly (reference only)** | Bound to `Composition for Pce`, `DomainId::Pce`, `PceMaster::{Cpu, Video, Cd}`, and `top-core`'s internal `System<Pce>`. Serves as a proven reference for `HuC6280` `Bus` wiring, video wait cycles, and IRQ pin collection. |

### 2.2. Existing Arcade infrastructure

| Crate / files | Reuse verdict | Required extensions for TourVisión |
|---|---|---|
| [`top-arcade`](../../../crates/top-arcade/Cargo.toml) (`src/driver.rs:1–154`, `src/cabinet.rs:1–128`, `src/nvram.rs:1–18`, `src/romset.rs:1–120`, `src/video.rs:1–32`) | **Reuse with small extensions** | 1. Append `BoardId::Tourvision` (`"tourvision"`) and later `BoardId::TourvisionV1` (`"tourvision_v1"`).<br>2. Add `top-arcade/src/romset/tourvision.rs` for BIOS (`tourvis` / `tourvisv1` auxiliary sets, explicit revision selection for `v4-60`..`v4-40` / `vt_2.0`..`vt_1.1`) and cartridge recipes.<br>3. **Multi-slot challenge:** ADR-0075's `GameDef` assumes one game set per launch. TourVisión has **4 independent cartridge slots**, each with a HuCard ROM (`≤1 MiB`) and an **8-bit Game ID** (`0x00–0xFF`). Extend `top-arcade` (or a TourVisión slot manifest) so a launch can mount 1–4 slots with per-slot Game ID metadata without abusing `RomSetDef` hacks.<br>4. **DIP banks:** `DriverInfo.dips: &'static [DipBank]` already supports multiple banks (`DSW1` + `DSW2`, two 8-bit banks matching `9000` and `A000`).<br>5. **NVRAM:** Declare `NvramKind::BatterySram` for V4 (`512 B` minimum or `8 KiB` if [U-6252](../../unknowns/U-6252-tourvision-powerfail-bbram.md) confirms full `D4465C` decode). |
| [`top-machine-arcade`](../../../crates/top-machine-arcade/Cargo.toml) (`src/drivers/mod.rs:1–248`, `src/run.rs:1–180`, `src/state.rs:1–120`) | **Reuse with driver arm** | Add `top-arcade-tourvision` (and transitively `top-i8085`, `top-i8155` via family layer — check `top-arch`!). Add `ArcadeMachine::Tourvision(Box<tourvision::Cabinet>)`, `DriverConfig::Tourvision(Config)`, `from_game` match arm for two DIP banks `[a, b]` and optional battery RAM, and `continuations: [u64; 2]` binding both `HuC6280` and `i8085` continuation identities. Note: `drivers/mod.rs:107–123` `Sink` already supports `frame_with_width` (needed because `HuC6260` switches dot dividers `/4`, `/3`, `/2` → 256/341/512 active pixels mid-frame or per game!). |
| [`top-session/src/arcade`](../../../crates/top-session/src/arcade/mod.rs) (`mod.rs:1–180, 290–460`, `devices.rs:1–120`) | **Reuse with targeted extensions** | 1. **Button mapping:** `devices.rs:17–28` defines `ARCADE_P1`/`ARCADE_P2` with `b1`–`b6`. Map `b1` → PCE Button II (`0x02`), `b2` → PCE Button I (`0x01`), `b3` → PCE Select (`0x04`); `start1`/`start2` → `0xB000` bits `0–1` on V4 (and Run on V1).<br>2. **Service / clear inputs:** `ARCADE_CABINET` already has `coin1`, `coin2`, `service` (map to `RST 6.5` bookkeeping), `service2` (map to `RST 7.5` clear time), and `board-test` (repurpose or add `ram-clear` for `PT` switch on `SID`).<br>3. **Audio rate:** `mod.rs:58` hardcodes `PCM_RATE = ratio(RATE, 1)` (`48_000` Hz). TourVisión emits 48 kHz stereo PCM via `PceMixer`, matching directly.<br>4. **Variable frame timing & width:** `mod.rs:309–326` currently advances by `driver.next_frame(from.edge)` (fixed rate). Because `HuC6260` CR D2 switches between 262 and 263 lines dynamically (and dot width varies), add a driver-supplied `next_frame` hook or emit completed fields from the VDC/VCE loop (`frame_with_width`).<br>5. **Cabinet-scoped NVRAM:** `cabinet_save` selects `NVRAM` (`decl: 0`). Battery RAM persists across soft resets and power cycles (subject to V4 `TRAP` checksum).<br>6. **Optional marquee / timer display:** TourVisión has an external 4-digit main timer, four 4-digit score counters, and 4 slot lamps. Expose their read-only state via family debugger extensions (`top-host-api/src/debug/family/arcade.rs`) rather than baking cabinet bezel pixels into the core framebuffer. |
| [`top-time/src/arcade.rs`](../../../crates/top-time/src/arcade.rs) (`lib.rs:116`, `arcade.rs:1–68`) | **Direct reuse (no changes)** | `DomainId::Arcade = 28` and `ArcadeTimebase(ClockRatio)` support any exact rational grid. |

### 2.3. New crates required

1. **`top-i8085`** (`layer = "chip"`, deps: `top-state`): Intel 8085A / NEC `D8085AHC` CPU core. Implements full 8080-compatible ISA plus `RIM`/`SIM`, `TRAP` (edge + level NMI), `RST 5.5` (level), `RST 6.5` (level), `RST 7.5` (rising-edge latch + reset via `SIM` bit 4), `SID`/`SOD` pins, interrupt masks, and `Bus` trait with exact T-state timing (`XT1 ÷ 2`). Verify against Intel 8085A manual and documented undocumented-opcode references (no dependency on `top-z80`, though Z80 test harness patterns are good inspiration).
2. **`top-i8155`** (`layer = "chip"`, deps: `top-state`): Intel 8155 / NEC `D8155HC` RAM + I/O + Timer chip. 256-byte static RAM (`8000–80FF`), Command/Status register (`+0`), Ports A (`+1`), B (`+2`), C (`+3`) with direction bits and Alt-1..Alt-4 modes (V4/V1 use output mode), and 14-bit down-counter timer (`+4` low, `+5` high+mode: single square, continuous square, single pulse, continuous pulse) generating `TIMER OUT` (`RST 5.5` inverted).
3. **`top-arcade-tourvision`** (`layer = "family"`, deps: `top-audio`, `top-cart`, `top-huc6270`, `top-huc6280`, `top-hucpsg`, `top-i8085`, `top-i8155`, `top-state`, `top-time`): Board assembly without kernel dependency. Owns:
   - `Config` (V4 vs V1 revision, `HuC6280` vs `HuC6280A`, DIPs, 4-slot Game IDs, `XT2` rate choice),
   - `Cabinet` / `Board` combining the two CPU/peripheral domains on `ArcadeTimebase`,
   - 4-slot `SlotCard` switcher + `74LS244` Game ID read at `0xF000` + slot-empty bits at `0xC000`,
   - `D8085AHC` ↔ `HuC6280` joypad mux / lockout / synthetic button injection,
   - `D8155HC` Port C shift registers (`time_shift`, `score_shift`) and `74LS247` decoded read-only display snapshot,
   - `D4465C` battery-backed RAM + `TRAP` power-fail hook + `PT` RAM-clear `SID` pin,
   - Clock-parametric single-VDC/VCE + PSG + `PceMixer` wrapper with `Port B bit 4` audio mute gate.

## 3. Dependency graph

Arrows indicate permitted Cargo dependencies under `top-arch` layering rules. Zero chip-to-chip, family-to-family, or machine-to-machine edges.

```text
top-runtime, top-session, top-content -> top-systems
top-systems -> top-machine-arcade

top-machine-arcade -> top-core, top-arcade, top-arcade-tourvision

top-arcade-tourvision (family) -> top-huc6280, top-huc6270, top-hucpsg
                               -> top-i8085, top-i8155
                               -> top-cart (pce), top-audio (pce)
                               -> top-state, top-time
```

> **Layering check:** Matching `crates/top-arcade-frogger/Cargo.toml`, `top-arcade-tourvision` keeps zero dependency on `top-arcade` (no `family -> family` edge); `top-machine-arcade` joins `top-arcade` and `top-arcade-tourvision`. `top-pce` stays completely untouched.

## 4. Scheduling, timebase, and savestate layout

### Proposed rational grid (`DomainId::Arcade = 28`)

Two exact integer grids are computed below — both fit comfortably in `u64`:

| Grid option | `ClockRatio` (Hz) | `u64` horizon | `XT1` (`6.144 MHz`) | `8085A` T (`3.072 MHz`) | `8155` timer (`192 kHz`) | `XT2` master | `HuC6280` hi/lo | `PSG` | `48 kHz` PCM |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **Provisional (retail NTSC `XT2`)** | `1_693_440_000_000 / 1` (`64 × PceTimebase`) | ~126 days | `275,625` | `551,250` | `8,820,000` | `78,848` (`64 × 1,232`) | `236,544` / `946,176` | `473,088` | `35,280,000` |
| **PCB marking (`XT2 = 21.32825 MHz`)** | `524_163_072_000 / 1` | ~407 days | `85,313` | `170,626` | `2,730,016` | `24,576` | `73,728` / `294,912` | `147,456` | `10,920,064` |

Start with the **provisional grid** (`1_693_440_000_000 / 1`), which matches `mamedev/mame` `pcecommn.h:26` and lets `top-audio::pce::PceMixer` operate with an exact `÷64` scale factor without changing its constants yet. When [U-6250](../../unknowns/U-6250-tourvision-xt2-clock.md) resolves the real oscillator frequency, switching `ClockRatio` and parameterizing `PceMixer` bumps only TourVisión's board `epoch`.

### Tie-break order at equal tick

Execute events strictly before the exclusive cut `target`. At an identical tick:
1. `D8155HC` timer edge (updates `RST 5.5` latch into `D8085AHC`),
2. `D8085AHC` T-state / instruction step (may write `8155` ports, changing slot select, `/RESET`, audio enable, lockout, joypad injection, or shift registers),
3. `HuC6270` / `HuC6260` video dot / line / IRQ1 edge,
4. `HuC6280` master edge (timer, IRQ1 sample, bus access to active slot ROM / WRAM / VDC / VCE / PSG / muxed joypad),
5. `HuC6280` PSG reload and `48 kHz` audio pair close (applying `Port B bit 4` mute gate).

**Reset gating:** While `D8155HC` Port B bit 5 is low, hold `HuC6280` (and its VDC/VCE/PSG reset line) in reset; release cleanly on the rising edge without resetting the `D8085AHC` or losing `8155`/battery RAM state.

### Proposed savestate paths (append-only, `schemas/arcade.lock`)

Assign unique four-byte tags (prefix `ATV` + unit byte, e.g., `ATVB`, `ATV8`, `ATV5`, `ATVS`, etc.) at implementation time. Shared chip tags stay in `schemas/shared.lock`.

| Path (trailing zeros omitted) | Contents |
|---|---|
| `0` | Existing `ARCD` machine header and `ARC0` (`BoardId`, tick, `DSW1`) |
| `1` | TourVisión board state: `DSW2`, active slot, joypad mux selector/latch, shift registers (`time_shift`, `score_shift`), decoded LED/lamp latches, audio-mute flag, PCE `/RESET` level, coin counters, next field/PCM phase |
| `2` | `HuC6280` CPU state and continuation |
| `3` | `HuC6270` VDC (scalars, 64 KiB VRAM, SATB) and `HuC6260` VCE (scalars, 512×9-bit palette) |
| `4` | `HuC6280` PSG (scalars, wave RAM) and `PceMixer` filter history |
| `5` | `D8085AHC` CPU state and continuation (`SID`, interrupt latches, `RIM`/`SIM` masks) |
| `6` | `D8155HC` state (256 B RAM, command/status, ports A/B/C, 14-bit timer counter/reload/mode) |
| `7` | V4 battery-backed RAM (`D4465C`) and `TRAP`-saved validity state |
| `8` | 8 KiB PC Engine work RAM |
| `9.slot` | Per-slot cartridge ID byte (`0x00–0xFF`, `0xFF` if empty); immutable ROMs bind into the fingerprint |

`Parameters.continuations: [u64; 2]` already fits both CPUs (`[huc6280_continuation_id, i8085_continuation_id]`). Fingerprint binds `BoardId`, `epoch`, `ClockRatio`, `Config` (V1/V4, CPU revision, `XT2` choice), both DIP banks, all 4 slot ROM digests + Game IDs, BIOS revision digest, and execution profile.

## 5. Multi-slot media and operator workflow

To support 1–4 simultaneous cartridges without distorting ADR-0075:
- **Single-game convenience launch:** Picking a single `pce_tourvision` set mounts it in slot 1 (`slot 0`), marks slots 2–4 empty (`0xC000` bits `5–7` high), and resolves `tourvis` BIOS (`v4-60` default; revision selectable).
- **Four-slot cabinet launch (later milestone):** Extend the Arcade launch options (or a small TourVisión slot manifest) to mount up to 4 verified HuCard sets with their declared 8-bit Game IDs.
- **Bad/unknown Game IDs:** Sets with unknown ID (`armedf`, `pleag4`, `xevious`) stay inventory-only or explicitly warn that the stock V4 BIOS lacks startup macros for `0xFF` ([U-6261](../../unknowns/U-6261-tourvision-unknown-game-ids.md)).
- **No CHD or disc support needed.**

## 6. Milestones and acceptance

```text
R0 (chip audit) -> M0 (top-i8085 + top-i8155 + synthetic dual-CPU test)
                -> M1 (V4 BIOS boot, RAM check, DIP/coin/timer/shift-register LEDs)
                -> M2 (single-slot HuCard + Game ID + 8155 joypad mux + A/V output)
                -> M3 (4-slot switcher + P1/P2 lockouts + bonus-time score + coin counters)
                -> M4 (battery-backed RAM + TRAP power-fail + PT clear)
                -> M5 (V1 revision + audio/video qualification + real-hardware checks)
```

| Done | Stage | Exit criteria |
|---|---|---|
| [ ] | **R0** | Confirm `top-huc6280`, `top-huc6270`, `top-hucpsg`, and `top-cart::pce` compile and pass existing tests; decide whether `PceMixer` ticks are parameterized now or scaled `÷64`. |
| [ ] | **M0** | Land `top-i8085` (passing Intel 8085A instruction, `TRAP`, `RST 5.5/6.5/7.5`, `RIM`/`SIM`, `SID`/`SOD` unit tests) and `top-i8155` (RAM, ports, all 4 timer modes). Prove synthetic dual-CPU `HuC6280` + `D8085AHC` reset/IRQ coupling inside `top-arcade-tourvision`. |
| [ ] | **M1** | Boot unmodified `V4-60` BIOS from reset (no carts inserted). Verify `8155` RAM check, `D4465C` check, `SWA`/`SWB` coin/time tables, `RST 5.5` timer cadence, and `Port C` shift-register LED decoding when coins are inserted. |
| [ ] | **M2** | Mount one verified retail-matching HuCard + Game ID in slot 1 (e.g., 256 KiB, 384 KiB, 512 KiB, and 768 KiB `raiden` cases). Verify BIOS resets PCE, plays startup macro via `Port A`, unlocks P1/P2 controls (except locked Select when table says `00`), renders video (`frame_with_width`) and outputs 48 kHz PCM gated by `Port B bit 4`. |
| [ ] | **M3** | Mount 4 distinct slots; test joystick Left/Right selection at `B000`, Start1/Start2 launch, 2P simultaneous 2× timer drain, P1+P2 Start return-to-select, bonus-time ("score") increment/drain across slot swaps, timeout grace period pause, and coin counter pulses. |
| [ ] | **M4** | Trigger `TRAP` power-fail save, reload cabinet NVRAM on cold boot, verify purchased time/scores survive; verify holding `PT` (`SID`) at power-on clears RAM; verify power-off *without* `TRAP` invalidates RAM if BIOS behaves that way. |
| [ ] | **M5** | Add `tourvision_v1` (`VT-2.0`/`VT-1.1`), resolve [U-6250](../../unknowns/U-6250-tourvision-xt2-clock.md)–[U-6264](../../unknowns/U-6264-tourvision-huc6280-revision.md) where hardware tests become available, verify RGB/stereo/clock deltas, and check savestate determinism across split/restore/rewind cuts. |

## 7. Verification, debugger, and execution profiles

- **CI without external media:** Synthetic `D8085AHC` ROM exercising `8155` timer modes, `TRAP`/`RST 5.5/6.5/7.5`, `SID`, `Port A/B/C` transitions, and `F000` Game ID reads; synthetic `HuC6280` ROM verifying joypad injection polarity (`Port A bit 4` high vs `bit 5` low), P1/P2/`Select` lockouts, `/RESET` release, audio mute gate, and 128/256/384/512/768 KiB slot mirroring; savestate cut-splitting tests before, on, and after every timer/reset/shift-latch edge.
- **Debugger extensions:** Expose side-effect-free views of `D8085AHC` PC/flags/IM, `8155` ports/timer, active slot, Game ID, `HuC6280` PC, lockout mask, decoded 4-digit main timer, four 4-digit score displays, and selection lamps through `crates/top-host-api/src/debug/family/arcade.rs`. Product strings go in `locales/<lang>/arcade.ftl` (followed by `tools/i18n/sync.py lock` and `lint`).
- **Execution profiles:** Ship **Exact** only initially ([VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md), [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md)). No hacks without an entry in [HACKS.md](../../process/HACKS.md). Candidate proved fast paths (only after Exact works): catching up `D8085AHC` and `HuC6280` independently up to the earliest `8155` timer edge, `Port A/B` write, video edge, or cut — matching the exact lazy-sync model already validated in `top-core/src/pce/run.rs`.
- **Clean-room hygiene:** Keep all BIOS ROMs, HuCards, and captures containing game bytes out of commits, issues, and PRs. Refer to media by SHA-1/CRC32 only.
