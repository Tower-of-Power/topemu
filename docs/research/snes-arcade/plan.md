<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo Super System & Super Famicom Box implementation plan

- 2026-12-29 · Arcade drivers `nss` and `sfcbox` · [hardware study](README.md)
- [U-6190..U-6209](../../unknowns/RANGES.md) · Audited against [main at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d)
- This plan allocates no `BoardId`, savestate chunk tag, `SourceId`, or `Cargo.toml` edge. All execution and compatibility claims remain **unverified**.

**Shortest route.** **NSS** should land first because TopEmu already has *every* CPU core it needs (`top-w65c816`, `top-sppu`, `top-spc700`, `top-sdsp`, and `top-z80`). Only four small peripheral chips are new (`top-s3520cf`, `top-m6m80011`, `top-rp5h01`, `top-m50458`). **Super Famicom Box** shares the SNES silicon, `top-s3520cf`, and `top-snes`'s existing `DSP-1` and `MARIO CHIP 1` (Super FX) coprocessors, and additionally requires a new `top-z180` (`HD64180RF6X`) core and `top-mb90082` OSD chip.

---

## 1. Architectural decisions

| # | Proposal | Rationale |
|---|---|---|
| D1 | Register `BoardId::Nss` (`"nss"`) and `BoardId::SfcBox` (`"sfcbox"`) inside the existing Arcade family ([ADR-0075](../../adr/0075-arcade-family.md)). | Both are commercial coin/pay-per-play cabinets with supervisor CPUs, BIOS menus, operator controls and multi-slot cartridge buses; neither belongs in the home SNES picker. |
| D2 | Extract a kernel-free SNES APU helper (`top-snes-apu` or inside `top-snes`? — see §2.2) so `top-spc700` and `top-sdsp` are reusable from `top-machine-arcade` without pulling in `top-core/src/snes` console orchestration. | Today `top-snes` does **not** depend on `top-spc700` or `top-sdsp`; they live inside `top-core/src/snes/apu.rs` ([audit §2.1](#21-crate-reuse-audit)). |
| D3 | Build standalone `chip`-layer crates for reusable silicon: `top-z180` (`HD64180`), `top-s3520cf` (shared by NSS & SFC Box), `top-m50458`, `top-mb90082`, `top-rp5h01`, and `top-m6m80011`. | Follows TopEmu's chip-per-crate rule; `top-s3520cf` serves both boards and `top-rp5h01` can later serve PlayChoice-10. |
| D4 | Use one exact rational `DomainId::Arcade` (tag `28`) tick grid of **`967_680_000_000 Hz`** for **both** boards ([§4](#4-time-grid-scheduling-av-and-state)). | Zero rounding error for `21.477272… MHz` SNES, `24.576 MHz` APU, `4.000 MHz` Z80, `9.216 MHz` (`PHI 4.608 MHz`) HD64180, `14.318181… MHz` OSD, `32,768 Hz` RTC, and `48,000 Hz` PCM (>220 days in `u64`). |
| D5 | Never commit ROMs, BIOSes, `RP5H01` byte tables/keys, or synthetic `BAD_DUMP` font ROMs (`mb90082_char.bin`). Load all firmware and security media exclusively from owner-supplied sets verified by CRC32/SHA-1. | Required by [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md) and `AGENTS.md`. |
| D6 | Composite SNES video and OSD inside an explicit presentation layer (separate planes in state/debug; combined composite output for player), keeping `Exact` as the only initial execution profile ([ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md)). | Avoids losing per-layer inspection while accurately modeling `IR3P32A` / `S-ENC A` superimposition once verified ([U-6197](../../unknowns/U-6197-nss-m50458-superimpose-and-font.md), [U-6205](../../unknowns/U-6205-sfcbox-mb90082-osd-and-font.md)). |

---

## 2. TopEmu crate reuse audit

### 2.1 Crate reuse audit

Paths and line numbers refer to [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d).

| Crate / module | Audited files & lines | Reuse status | What works directly / gaps & required changes |
|---|---|---|---|
| **`top-w65c816`** (`chip`) | `Cargo.toml:1–17`, `src/lib.rs:1–120` | **Direct reuse (100%)** | `#![no_std]`, zero float, cycle-by-cycle `CycleProposal` core. Works identically for `5A22-02` in both NSS and SFC Box. Keep running through runaway `BRK` storms for SFC Box `ATROM` recovery ([U-6207](../../unknowns/U-6207-sfcbox-watchdog-and-reset-lines.md)). |
| **`top-sppu`** (`chip`) | `Cargo.toml:1–17`, `src/lib.rs:1–120` | **Direct reuse (100%)** | Catch-up `S-PPU1` (`5C77`) + `S-PPU2` (`5C78`) renderer with explicit revision reporting (`1` for NSS `5C78-01`, `3` for SFC Box `5C78-03`). No changes needed for SNES layer; OSD overlays sit downstream. |
| **`top-spc700`** (`chip`) | `Cargo.toml:1–17`, `src/lib.rs:1–120` | **Direct reuse (100%)** | Standalone `S-SMP` core with `#![no_std]`. Needs board-side gating for NSS `$01.W` mute/halt/reset ([U-6194](../../unknowns/U-6194-nss-cn4-cn5-and-sound-halt.md)) and SFC Box `$81.W.0` reset. |
| **`top-sdsp`** (`chip`) | `Cargo.toml:1–17`, `src/lib.rs:1–120` | **Direct reuse (100%)** | 32-step interleaved `S-DSP` sequencer producing `32,000 Hz` stereo `SampleStems`. Exact match for both discrete `CXD1222Q-1` boards. |
| **`top-z80`** (`chip`) | `Cargo.toml:1–22`, `src/lib.rs:1–120` | **Direct reuse for NSS (100%); insufficient for SFC Box** | Resumable bus-cycle-accurate `Z84C00` CMOS core with NMI support (already used in `top-arcade-frogger`). Reused directly for NSS supervisor at `4.000 MHz`. **Gap:** does **not** implement Hitachi `HD64180`/Z180 extensions (`MLT`, `TST`, `OTIM`/`OTDM`, `SLP`, MMU `CBR/BBR/CBAR`, internal I/O `$00–$3F`, `CSI/O`, `ASCI`, `Timer 0/1`). SFC Box needs a new `top-z180` crate. |
| **`top-snes`** (`family`) | `Cargo.toml:1–34`, `src/sys.rs:754–846`, `src/board.rs:1–120,912–938`, `src/decode.rs:1–76`, `src/audio.rs:1–80`, `src/cart.rs:1–60`, `src/chips/nec_dsp.rs:1–45`, `src/chips/superfx.rs:1–45`, `src/chips/misc.rs:3–828` | **High reuse + 3 targeted gaps** | Reuses `Board::NtscShvc211` (NSS `2/1/1`, stepping open in [U-6193](../../unknowns/U-6193-nss-snes-cpu-stepping-and-dsw.md)), `Board::Ntsc3Chip213` (SFC Box `2/1/3`), `decode.rs` bus speeds/WRAM mirrors, `audio.rs` (`45,056/39,375` exact ratio), `ipl.rs`, `io.rs`, `math.rs`, `peripheral.rs`, `chips/nec_dsp.rs` (`DSP-1A/1B` for `PSS-61` *Super Mario Kart*), and `chips/superfx.rs` (`MARIO CHIP 1` — already cites `PSS61` at line `34–36`!). **Gaps:** (1) `top-snes` does **not** depend on `top-spc700`/`top-sdsp`; (2) `chips/misc.rs` implements Epson `RTC-4513` & Sharp `S-RTC`, **not** `S-3520CF`; (3) `decode.rs`/`io.rs` lack hooks for NSS `$4100` DIPs, `$4016.2` game-over flag, full joypad-stream disconnect, and SFC Box `$C0`/`$C1` multi-slot A-bus remapping + `WRIO`/`RDIO` bidirectional line wiring. |
| **`top-core/src/snes`** (`machine`) | `mod.rs:1–120`, `apu.rs:1–120`, `scheduler.rs:1–60`, `Cargo.toml:48,50,79` | **Partial reuse (extract APU)** | `apu.rs` owns the `Smp`+`Dsp` pairing and port latches (`$2140–$217F` ↔ `$F4–$F7`), while `scheduler.rs` is bound to `DomainId::Snes` / `SnesTimebase`. **Do not** depend on `top-core/src/snes` directly with two schedulers; extract the kernel-free `Apu` pairing (or mirror its small wrapper using `top-spc700` + `top-sdsp` directly inside `top-machine-arcade`). |
| **`top-arcade`** (`family`) | `Cargo.toml:1–20`, `src/driver.rs:9–154`, `src/romset.rs:1–55`, `src/cabinet.rs:1–120`, `src/nvram.rs:1–18` | **Direct reuse + small extensions** | Reuses `DriverInfo`, `DriverRegistry`, `RomSetDef`/`Layout`, `LoadOp`, `DipBank`, `NvramKind` (`BatterySram`, `Eeprom93c46`, `RtcNvram`, `Flash`, `Fram`), `ScreenSpec`. **Extensions needed:** (1) append `BoardId::Nss` and `BoardId::SfcBox`; (2) add `romset/nss.rs` & `romset/sfcbox.rs` with explicit firmware-revision selection (so multiple `IC14` / `KROM` revisions do not collide at offset 0); (3) add `NvramKind::EepromM6m80011` (or generalize serial EEPROM) for the 128-byte NSS EEPROM; (4) `cabinet.rs` `CabinetInput` covers 4× 11-bit players + 8 switches, so NSS front-panel buttons (`Game 1–3`, `Inst`, `Page Up/Down`, `Restart`) and SFC Box 6-position keyswitch + `GAME/TV`/`RESET` need typed cabinet extensions. |
| **`top-machine-arcade`** (`machine`) | `Cargo.toml:1–28`, `src/drivers/mod.rs:1–180`, `src/run.rs:1–100`, `src/state.rs:1–60` | **Direct reuse + wiring** | Reuses `Arcade`, `ArcadeMachine`, `DriverConfig`, `Parameters`, `Sink`. Needs new `drivers/nss.rs` and `drivers/sfcbox.rs`, closed enum arms, `Parameters`/`DriverConfig` entries, and `top-core` re-export of `top-w65c816`/`top-sppu`/`top-spc700`/`top-sdsp`/`top-z80` (or direct chip dependencies via `top-arcade-nss` / `top-arcade-sfcbox` family crates matching `top-arcade-frogger`). **Note:** `Parameters.continuations` currently holds `[u64; 2]`; NSS has **3 CPUs** (`5A22`, `S-SMP`, `Z80`) and SFC Box has **3 CPUs + optional coprocessors** (`5A22`, `S-SMP`, `HD64180`, `DSP-1`, `GSU`), so continuation slots must be widened or moved into per-driver config. |
| **`top-session/src/arcade`** (`session`) | `mod.rs:1–180`, `devices.rs:1–134`, `debug.rs:1–60` | **Direct reuse + multi-save & input extensions** | Currently `cabinet_save()` returns one primary `SaveId` (plus `CPS3` special-case slots `2–4` at `mod.rs:42–57`) and `started()` assumes a fixed `48 kHz` `PCM_RATE` (`mod.rs:63`). **Extensions needed:** (1) add multi-device save slots for NSS (`M6M80011` 128 B, `S-3520CF` 15 B, per-slot cart SRAM 8 KiB/2 KiB) and SFC Box (`PU 0871-101` 32 KiB, `S-3520CF` 15 B, `PSS-61` cart SRAM); (2) add `DeviceControls` descriptors in `devices.rs` for SNES 12-button pads (`B/Y/Sel/Start/D-Pad/A/X/L/R`), NSS front-panel buttons, and SFC Box keyswitch/panel buttons; (3) extend `debug.rs` read-only `Probe` once Arcade family debug extensions land. |
| **`top-runtime/src/family/arcade.rs`** | `arcade.rs:1–80` | **Extensions needed** | Generic `SAVES` currently hardcodes fixed `256` B battery and `128` B EEPROM (`arcade.rs:41–59`) alongside `cps3::*`. Add `nss.rs` and `sfcbox.rs` submodules modeled on `arcade/cps3.rs` to mount multiple independently-owned saves under [ADR-0070](../../adr/0070-save-media.md). |
| **`top-time/src/arcade.rs`** | `arcade.rs:1–68` | **Direct reuse (100%)** | `ClockRatio` + `ArcadeTimebase` (`DomainId::Arcade = 28`) already support `967_680_000_000 / 1`. |
| **`top-host-api/src/debug/family/`** | directory listing | **Gap** | No `arcade.rs` exists yet; coordinate adding one when implementing per `CONTRIBUTING.md`. |

### 2.2 Proposed dependency graph

Respects `top-arch` layering strictly (no chip→chip, family→family cross-coupling, or machine→machine edges):

```text
top-runtime, top-session, top-content -> top-systems (facade)
top-systems -> top-machine-arcade

top-machine-arcade -> top-core, top-arcade
                   -> top-arcade-nss     (family, NSS board + Z80/SNES bridge)
                   -> top-arcade-sfcbox  (family, SFC Box board + HD64180/SNES bridge)

top-arcade-nss    -> top-snes, top-w65c816, top-sppu, top-spc700, top-sdsp,
                     top-z80, top-m50458, top-rp5h01, top-m6m80011, top-s3520cf,
                     top-audio, top-bus, top-state, top-time
top-arcade-sfcbox -> top-snes, top-w65c816, top-sppu, top-spc700, top-sdsp,
                     top-z180, top-mb90082, top-s3520cf,
                     top-audio, top-bus, top-state, top-time
```

> **Note:** Check `top-arch` rules for `family -> family` edges: `top-snes` is already declared `layer = "family"` (`top-snes/Cargo.toml:30`). If `top-arch` forbids `top-arcade-nss` depending on `top-snes`, either compose `top-snes` + `top-arcade-nss` directly in `top-machine-arcade` (preferred, matching `atomiswave`'s plan where the machine joins two families!) or extract shared SNES-bus helpers to a library crate. Do **not** add an exception.

### 2.3 New chip crates required

| Crate | Silicon | Used by | Key scope & open unknowns |
|---|---|---|---|
| `top-s3520cf` | Seiko Epson `S-3520CF` RTC | **Both** NSS & SFC Box | 4-bit serial nibble protocol, 8-clock delay, modes `0/2/3`, 15-byte NVRAM, `STA`/`LOST`/`24/12`/`30ADJ`. [U-6199](../../unknowns/U-6199-s3520cf-rtc-protocol-and-nvram.md). |
| `top-m50458` | Mitsubishi `M50458-001SP` OSD | NSS | LSB-first 16-bit serial framing, 24×12 VRAM, regs `$120–$127`, separate pixel/key plane for `IR3P32A` mixing; owner-supplied font ROM only. [U-6196](../../unknowns/U-6196-nss-m50458-clock-and-regs.md), [U-6197](../../unknowns/U-6197-nss-m50458-superimpose-and-font.md). |
| `top-rp5h01` | Ricoh `RP5H01` serial PROM | NSS (and future PlayChoice-10) | 64+8-bit counter, 6/7-bit test mask `0x57`, reset-release/falling-clock-edge suppression quirk; reads owner-supplied 16 B PROM image by hash. [U-6198](../../unknowns/U-6198-nss-rp5h01-polarity-and-glitch.md). |
| `top-m6m80011` | Mitsubishi `M6M80011AP` EEPROM | NSS | 64×16-bit (128 B) array, LSB-first opcodes `C5/05/25/15/95`, `RDY/BUSY` line. [U-6195](../../unknowns/U-6195-nss-eeprom-m6m80011-protocol.md). |
| `top-z180` | Hitachi `HD64180RF6X` (Z180) | SFC Box | Full Z180 ISA (`MLT`, `TST`, `OTIM`/`OTDM`, `SLP`, trap), 19-bit MMU (`CBR/BBR/CBAR`), internal I/O `$00–$3F` (no high-byte mirror), `Timer 0/1`, `CSI/O`, `ASCI0/1`, `INT0/1/2`. [U-6200](../../unknowns/U-6200-sfcbox-hd64180-clock.md). |
| `top-mb90082` | Fujitsu `MB90082-001` OSD | SFC Box | Two-byte serial command parser (`80h–E8h`), 24×12 grid, fill delay, separate pixel/key plane for `S-ENC A` mixing; owner-supplied font ROM only (no synthetic ROM bundled). [U-6205](../../unknowns/U-6205-sfcbox-mb90082-osd-and-font.md). |

---

## 3. Arcade integration (media, controls, saves)

### 3.1 Multi-slot ROM sets & firmware

- **NSS (`top-arcade/src/romset/nss.rs`):**
  - Auxiliary BIOS set `nss` supporting explicit revision selection among `nss-c.ic14` (v02), `nss-ic14.02.ic14` (v03a), and `nss-v3.ic14` (v03b) without colliding at offset `0`.
  - Per-game cartridge recipe declares 3 distinct regions: `MainCpu` (SNES PRG ROM, LoROM), `Other(INST_ROM)` (32 KiB `27C256`, upper 8 KiB mapped to Z80 `$C000–$DFFF`), and `Key` (16 B `RP5H01` image). Mark `nss_smas` inventory-only (`BAD_DUMP` PRG + `NO_DUMP` PROM).
  - Multi-cart slot loading: allow mounting up to 3 verified NSS cartridge sets into `CN11`/`CN12`/`CN13` (`$01.W[3:2]` selects slot `0..2`, `3`=none), defaulting to slot 0 for single-game launch and preserving slot 1–2 empty/erased.
- **Super Famicom Box (`top-arcade/src/romset/sfcbox.rs`):**
  - Auxiliary BIOS set `sfcbox` (`krom1.ic1` 64 KiB vs `krom2.00.ic1` 128 KiB, selectable explicitly).
  - Mandatory slot-0 base cart `pss61` (`grom1-1.ic1`, `atrom-4s-0.rom5`, `shvc-mk-0.rom12` + `DSP-1A/1B` ROM, `shvc-4m-1.rom3`, `shvc-fo-1.ic20` + `MARIO CHIP 1`).
  - Optional slot-1 expansion cart (`pss62`, `pss63`, or `pss64`), preserving `pss64`'s open socket-order flag ([U-6208](../../unknowns/U-6208-sfcbox-slot-media-and-pss64.md)).

### 3.2 Cabinet controls & DIP switches

- **NSS:** Two full 12-button SNES pads (`B/Y/Select/Start/D-Pad/A/X/L/R`), cabinet coins 1/2, Service, plus NSS front-panel buttons (`Game 1`, `Game 2`, `Game 3`, `Instructions`, `Page Down`, `Page Up`, `Restart`). Per-cartridge 8-bit `DIPSW8` bank mapped at SNES `$4100.R`.
- **SFC Box:** Two full 12-button SNES pads (routed via `$83–$87` bridge), optional `INT0` coin pulse, front-panel `GAME/TV` & `RESET` buttons, and 6-position keyswitch (`Play 0/1/2`, `Self-Test`, `Options`, `Relay Off`).

### 3.3 Persistent media ([ADR-0070](../../adr/0070-save-media.md))

| Board | Device | Size | Owner | Notes |
|---|---|---:|---|---|
| NSS | `M6M80011AP` EEPROM | 128 B | Cabinet | Coinage, per-game price/time, freeplay, music |
| NSS | `S-3520CF` RTC NVRAM | 15 B | Cabinet | Calendar phase + mode 2/3 RAM |
| NSS | Cart SRAM (`ROM-B` / `X1-ROM-C`) | 8 KiB / 2 KiB | Per-slot cart | *F-Zero* (`8 KiB`), *Contra III* (`2 KiB`) |
| SFC Box | `SRM20257LM12` SRAM | 32 KiB | Cabinet (`PU 0871-101`) | Accounting & self-diagnostics; `$A0.W.7` protect |
| SFC Box | `S-3520CF` RTC NVRAM | 15 B | Cabinet | Calendar phase + mode 2/3 RAM |
| SFC Box | `PSS-61` Cart SRAM | 128 KiB + 32 KiB | Slot-0 cart | Shared with `ATROM` and slot-1 games via `$C0`/`$C1` |

Never write back into source archives. Detach mismatched-length saves without overwriting them.

---

## 4. Time grid, scheduling, A/V and state

### 4.1 Exact rational clock grid (`DomainId::Arcade = 28`)

Both boards share **`ClockRatio::new(967_680_000_000, 1)`** (~220 days continuous `u64` runtime):

| Clock domain | Exact frequency (Hz) | Ticks per edge | Verification |
|---|---:|---:|---|
| SNES master (`5A22` / `S-PPU`) | `236,250,000 / 11` (`945/44 MHz`) | `45,056` | Exact |
| SNES APU resonator (`X2`) | `24,576,000` | `39,375` | Matches `top-snes/src/audio.rs` (`45,056 / 39,375`) |
| Native S-DSP sample (`X2 / 768`) | `32,000` | `30,240,000` | Exact (`768 × 39,375`) |
| NSS Z80 (`Z84C0006`) | `4,000,000` | `241,920` | Exact |
| SFC Box `X3` (`HD64180` input) | `9,216,000` | `105,000` | Exact (`PHI = 4,608,000 Hz` → `210,000` ticks) |
| OSD crystal (`M50458` / `MB90082`) | `157,500,000 / 11` (`4×315/88 MHz`) | `67,584` | Exact (`1.5 × 45,056`) |
| `S-3520CF` RTC | `32,768` | `29,531,250` | Exact (1 s = `967,680,000,000` ticks) |
| Host PCM output | `48,000` | `20,160,000` | Exact |

### 4.2 Deterministic tie order

Execute events strictly before the exclusive Arcade cut. On equal tick edges, settle in fixed order:
1. RTC / external coin & operator edge latches
2. Supervisor CPU (`Z80` or `HD64180`) bus/I/O/timer/interrupts (including `/RESET`, `/HALT`, `$C0`/`$C1` bank switches, `WRIO`/`RDIO`, joypad bridge)
3. SNES `5A22` + DMA/HDMA + `S-PPU` beam/raster
4. SNES `S-SMP` / `S-DSP` 32-step sequencer and optional cartridge coprocessors (`DSP-1`, `GSU`)
5. OSD shift-register / raster output (`M50458` or `MB90082`)
6. `48,000 Hz` audio mixer close and field publication

### 4.3 Video & audio composition

- Emit SNES PPU frames (`256×224` / `512×224` hires / interlace) and OSD frames (`288×216` nominal) as separate internal planes; composite OSD over SNES for player output once superimposition parameters are verified ([U-6197](../../unknowns/U-6197-nss-m50458-superimpose-and-font.md), [U-6205](../../unknowns/U-6205-sfcbox-mb90082-osd-and-font.md)). Offer a diagnostic dual/plane view in the Arcade debugger.
- Resample `32,000 Hz` S-DSP output to `48,000 Hz` deterministically using exact `2/3` framing (matching `top-snes/src/audio.rs`), applying NSS `$01.W.5` mute at the post-DAC (`AN5836`) stage so `S-SMP`/`S-DSP` keep running unless hardware shows otherwise ([U-6194](../../unknowns/U-6194-nss-cn4-cn5-and-sound-halt.md)).

### 4.4 Savestate identity hierarchy

Keep existing `ARCD` machine tag and `ARC0` header at `[0,0,0,0]`. Proposed board-private paths (exact 4-byte tags assigned at implementation and appended to `schemas/arcade.lock`; shared chips stay in `schemas/shared.lock`; extend `crates/top-systems/tests/standalone_ids/arcade.rs`):

| Path | NSS contents | Super Famicom Box contents |
|---|---|---|
| `[0]` | `ARCD` / `ARC0` (board ID, tick, DIP bank) | `ARCD` / `ARC0` (board ID, tick, DIP/keyswitch state) |
| `[1]` | Board latches (`$00–$07`, `$80–$84`), slot select, watchdog, audio mute, WRAM WP, `8 KiB` Z80 RAM | Board latches (`$80–$87`, `$A0`, `$C0–$C1`), `WRIO` bridge, watchdog, `32 KiB` `SRM20257` |
| `[2]` | `top-z80` CPU state | `top-z180` CPU + MMU + timers + `CSI/O`/`ASCI` |
| `[3]` | `top-w65c816` + 5A22 DMA/timers + `128 KiB` S-WRAM | `top-w65c816` + 5A22 DMA/timers + `128 KiB` S-WRAM |
| `[4]` | `top-sppu` + VRAM/OAM/CGRAM | `top-sppu` + VRAM/OAM/CGRAM |
| `[5]` | `top-spc700` + `top-sdsp` + `64 KiB` ARAM | `top-spc700` + `top-sdsp` + `64 KiB` ARAM |
| `[6]` | `top-m50458` VRAM + regs + shift phase | `top-mb90082` VRAM + regs + cmd flip-flop |
| `[7]` | `top-s3520cf` RTC + `15 B` NVRAM + phase | `top-s3520cf` RTC + `15 B` NVRAM + phase |
| `[8]` | `top-m6m80011` EEPROM (`128 B`) + shift state | `PSS-61` `DSP-1` + `MARIO CHIP 1` + cart SRAM |
| `[9.slot]` | Active slot `RP5H01` counter/mode + cart SRAM | Slot-0/1 active bank state |

---

## 5. Milestones and exit criteria

### Track A — Nintendo Super System (`nss`)

| Done | Stage | Exit criteria |
|---|---|---|
| [ ] | N0 — New chip crates | `top-s3520cf`, `top-m6m80011`, `top-rp5h01`, `top-m50458` compile `#![no_std]`, pass unit tests (including `RP5H01` simultaneous reset/clock quirk and `M6M80011` `95h` status). |
| [ ] | N1 — Synthetic Z80 + SNES bring-up | `BoardId::Nss` boots a project-owned synthetic Z80 BIOS + SNES test ROM: verifies `$8000/$9000` WP, `$01.W` reset/halt/slot/mute, `$4100` DIPs, `$4016.2` game-over, bit-17 joypad disconnect, watchdog ack. |
| [ ] | N2 — Owner BIOS & menu | With owner-supplied `nss-ic14.02.ic14` (and `nss-c.ic14`), reaches self-test and menu, saves/reloads `M6M80011` coinage + `S-3520CF` time across cold boot. |
| [ ] | N3 — First playable Type-A/B/C sets | *Super Mario World* (`nss_smw`), *F-Zero* (`nss_fzer`, 8 KiB SRAM), and *ActRaiser* (`nss_actr`, `$4100`/`$4101` DIP read) pass `RP5H01` check, accept coins, launch, play, hold timer/game-over, and return to menu. |
| [ ] | N4 — Multi-slot & `X1-ROM-C` | 3-slot simultaneous launch (*SMW* + *F-Zero* + *Super Tennis* on `nss-c.ic14`), *Contra III* (`nss_con3`, 2 KiB SRAM), and remaining dumped sets; `nss_smas` stays inventory-only. |
| [ ] | N5 — Superimpose & savestate determinism | Verified `IR3P32A` overlay mixing (once [U-6197](../../unknowns/U-6197-nss-m50458-superimpose-and-font.md) settles), savestate round-trip mid-frame/mid-serial-transfer, and zero divergence vs uninterrupted run. |

### Track B — Super Famicom Box (`sfcbox`)

| Done | Stage | Exit criteria |
|---|---|---|
| [ ] | S0 — New chip crates | `top-z180` (`HD64180RF6X`: opcodes, MMU, `Timer 0/1`, `CSI/O`, `ASCI`, interrupts) and `top-mb90082` pass synthetic unit tests (no bundled font ROM). |
| [ ] | S1 — Synthetic HD64180 + mapper | Project-owned test firmware exercises `$C0`/`$C1` LoROM/HiROM/SRAM/slot switching, `WRIO`/`RDIO` handshake, `$83–$87` joypad bridge, `$A0.W.7` SRAM protect, and `BRK`-storm `/RESET` recovery. |
| [ ] | S2 — Owner `KROM` + `PSS-61` boot | Unmodified `KROM 1.00`/`2.00` + `PSS-61` boots past self-test and `ATROM-4S-0` crash/reset recovery to the game-selection menu; persists `SRM20257` and `S-3520CF`. |
| [ ] | S3 — `PSS-61` titles + coprocessors | *Super Mario Collection* (LoROM), *Super Mario Kart* (`DSP-1A/1B`), and *Star Fox* v1.1 (`MARIO CHIP 1` / Super FX) launch from menu, play, soft-reset via `L+R+Select+Start`, and return to menu. |
| [ ] | S4 — Dual-slot expansion | Slot-1 `PSS-62` and `PSS-63` (+ `PSS-64` once [U-6208](../../unknowns/U-6208-sfcbox-slot-media-and-pss64.md) confirms socket order) expose 5-game menu and share `PSS-61` SRAM correctly. |
| [ ] | S5 — OSD overlay & determinism | `MB90082` overlay (with owner-supplied font once dumped) and mid-transfer savestate round-trip match uninterrupted execution. |

---

## 6. Verification, debugger & execution profiles

- **CI (no external media):** Synthetic Z80/HD64180/5A22 ROMs exercising every I/O port, watchdog transition, serial bit boundary, `$C0`/`$C1` live remapping, `BRK` storm recovery, coin pulse timing, and savestate restore one tick before/on/after each edge. Keep `single-source` comparison tests tagged explicitly.
- **Debugger extensions:** Expose side-effect-free inspection of supervisor PC/MMU, slot select, `$C0`/`$C1` latches, `WRIO`/`RDIO` pins, watchdog flag, OSD VRAM, RTC registers, and EEPROM/PROM state via `crates/top-host-api/src/debug/family/arcade.rs` (once created). Put player-facing strings in `locales/<lang>/arcade.ftl`.
- **Execution profiles:** Offer **`Exact` only** initially ([VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md), [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md)). No BIOS HLE, skipped `RP5H01` checks, fake watchdog clearing, or automatic coin injection.
