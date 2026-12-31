<!-- SPDX-License-Identifier: MPL-2.0 -->
# Nintendo NES-based arcade boards implementation plan

- 2026-12-29 · Arcade drivers `vs_unisystem`, `vs_dualsystem`, `playchoice10` · [hardware study](README.md)
- [U-6160..U-6189](../../unknowns/RANGES.md) · Proposal against
  [main at 2e19e69f4257be9a15838d8b08dcaac3ed11185d](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d).
  Paths and line numbers below refer to that revision under `crates/`.
- This plan allocates no `BoardId` discriminant, savestate chunk tag, or
  `SourceId` value ahead of merge. All Vs. System and PlayChoice-10 execution
  and compatibility claims remain **unverified**.

**Shortest route.** TopEmu already implements cycle-exact Ricoh `RP2A03` CPU
(`top-6502`), `RP2C02` raster PPU (`top-ppu`), `RP2A03` APU + integer non-linear
DAC (`top-apu`), Z80 (`top-z80`), and nearly every NES cartridge mapper used by
Vs. System and PlayChoice-10 (`top-cart::nes`). Reaching a first playable
**Vs. UniSystem** game requires only four focused steps: (1) extract the
board-agnostic `DmaArbiter` and `PpuRegs` adapter from `top-core::nes` down
into `top-nes`, (2) add RGB `PpuRevision` variants (`RP2C03`, `RP2C04`,
`RC2C05`) to `top-ppu`, (3) add Mapper 99 and the Vs. I/O/board assembly in a
new `top-arcade-nes` family crate, and (4) register `vs_unisystem` in
`top-arcade` / `top-machine-arcade` / `top-session::arcade`. **Vs. DualSystem**
then instantiates two Vs. board units over shared 2 KiB RAM and cross-IRQ, and
**PlayChoice-10** pairs one NES unit (`RP2C03B`) with `top-z80`, the Z80 menu
video generator, `RP5H01`, and the 10-slot backplane.

## 1. Decisions and ownership

| # | Proposal | Reason |
|---|---|---|
| D1 | Register under `Family::Arcade` ([ADR-0075](../../adr/0075-arcade-family.md)) with three explicit `BoardId` variants (`VsUniSystem`, `VsDualSystem`, `PlayChoice10`) and one shared family crate `crates/top-arcade-nes`. | Each board has distinct clock grid, CPU topology, DIP count, and screen contract; sharing `top-arcade-nes` avoids duplicating RGB PPU palette decoding, Mapper 99 / Vs. bus wrappers, and NES-arcade adapters. |
| D2 | Parameterize `top-ppu::PpuRevision` for `RP2C03B`/`G`, `RP2C04-0001..0004`, and `RC2C05-01..05` without changing `PpuState` layout or retail `RP2C02G`/`RP2C07`/`UA6538` behaviour. | Preserves every retail NES `schemas/nes.lock` layout and `NESV` v1 digest byte-for-byte while sharing the exact dot pipeline, scroll engine, and OAM evaluation. |
| D3 | Extract board-agnostic `DmaArbiter` (`top-core/src/nes/dma.rs`) and `PpuRegs` (`top-core/src/nes/ppu_regs.rs`) into `top-nes` (`layer = "family"`), and let `top-arcade-nes` declare `contains = ["top-nes"]`. | `tools/arch_lint.py` forbids family crates from depending on `top-core` and forbids machine-to-machine edges. Because Vs. System and PlayChoice-10 physically contain NES silicon, `contains = ["top-nes"]` matches `tools/arch_lint.py`'s physical-containment rule and keeps one DMA/PPU core for both retail NES and NES-arcade. |
| D4 | Reuse `top-cart::nes` mappers directly (`Nrom`, `Discrete`, `Mmc1`, `Mmc3`/`DxRom` 206, `Sunsoft-3` 67, `VRC1` 75); add Mapper 99 (including 40 KiB *Vs. Gumshoe*) and Mapper 151 (4-screen `VRC1`) plus Vs. `$5000–$5FFF` protection overlays. Keep retail `System<Nes>` refusing Vs./PC10 iNES headers (`ADR-0029 §1.5`). | Avoids rewriting 7+ existing NES mappers and keeps MAME ZIP/7z arcade sets routed through `Family::Arcade` (ADR-0075 §3) without weakening retail NES header validation. |
| D5 | Run Vs. UniSystem and Vs. DualSystem on `ClockRatio::new(472_500_000, 11)` (`2 × 21.477272 MHz` half-master grid) and PlayChoice-10 on `ClockRatio::new(3_780_000_000, 1)` (`3.78 GHz` exact LCM grid) under `DomainId::Arcade`. | Every clock edge — Z80 (`945` ticks), NES half-master (`88`), PPU dot (`704`), 2A03 CPU (`2,112`), APU (`4,224`), and 48 kHz PCM (`78,750`) — falls on an exact integer tick with zero drift and a 154.6-year `u64` horizon. |
| D6 | Separate synchronous twin gameplay monitors (**Vs. DualSystem**) from asynchronous secondary instruction monitors (**PlayChoice-10**): adopt an `ADR-0063` dual-view contract (`ViewSet` / `VMV1`) for Vs. DualSystem and `ADR-0078` `CoreSession::aux` (`AuxTap` / `AUX1`) for PlayChoice-10 dual-monitor mode (with hardware RGB mux onto main `VideoOut` for single-monitor PC10). | Vs. DualSystem's two `RP2C0x` CRTs share one crystal, resolution, and frame rate; PlayChoice-10's Z80 menu CRT has an independent clock, refresh, pixel format, and role. Both preserve uncontaminated per-screen canonical digests while letting `top-session::arcade` compose host presentation cleanly. |
| D7 | Exclude **FamicomBox / FamicomStation** from `top-arcade-nes` and ADR-0075. | FamicomBox uses composite `RP2C02G`, no Z80, 16 EXP-pin CIC slots, and hotel CATV/keyswitch I/O ([Study §5](README.md#5-boundary-against-famicombox)). |

Follow [CONTRIBUTING](../../../CONTRIBUTING.md) and
[clean-room policy](../../process/CLEAN-ROOM.md). Every new module starts with
a `//!` hardware specification header covering overview, register map, numbered
quirks, confidence levels, unknowns, and pinned file/line references.

## 2. TopEmu crate reuse audit

### 2.1 Audit of existing crates on `main`

Every crate below was audited at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`.

| Audited crate and files | Current role | Reuse in `nes-arcade` | Required parameterization or extraction |
|---|---|---|---|
| [top-6502](../../../crates/top-6502/src/bus.rs) `bus.rs:1–140`, `cpu.rs`, `lib.rs` (`layer = "chip"`) | Frozen NMOS `Cpu<Rp2a03>` with resumable `Proposal`/`Receipt`/`hold`/`grant`/`sample`/`effect`/`complete` bus contract | **Direct 100% reuse** (1× for Vs. UniSystem & PC10, 2× for Vs. DualSystem) | None. `Cpu<Rp2a03>` already models decimal-disabled Ricoh 6502, DMA hold-eligibility (`Proposal::would_read_now()`), and `Lines { irq_low, nmi_low, so_low }`. |
| [top-ppu](../../../crates/top-ppu/src/bus.rs) `bus.rs:1–135`, `regs.rs:141–390`, `state.rs:47–310`, `pipeline.rs:40–160` (`layer = "chip"`) | `PpuRevision::{Rp2c02g, Rp2c07, Ua6538}`, `PpuState`, `PpuBus`, `Ppu::tick_dot_with`, `read_reg`/`write_reg`/`peek_reg` | **Direct reuse with small `PpuRevision` extension** | Append RGB `PpuRevision` variants (`Rp2c03b`, `Rp2c03g`, `Rp2c04_0001..0004`, `Rc2c05_01..05`). Return `false` from `has_odd_frame_skip()` for all arcade RGB variants (`U-6160`). Add `const fn swaps_ctrl_mask(self) -> bool` (swapping `addr & 7` `0 <-> 1` in `regs.rs:write_reg` for `Rc2c05_01..04`) and `const fn status_id(self) -> Option<(u8, u8)>` (injecting `(mask, value)` into `regs.rs:read_status` and `peek_reg` for `Rc2c05_*`; `U-6161`, `U-6162`). Keep `PpuState` fields and `Rp2c02g`/`Rp2c07`/`Ua6538` behaviour untouched. |
| [top-apu](../../../crates/top-apu/src/lib.rs) `lib.rs:1–160`, `mixer.rs:1–120`, `resampler.rs:1–120` (`layer = "chip"`) | `RP2A03` 5-channel APU, `PULSE_LUT` + exact `u64` `tnd()` DAC, `Resampler` | **Direct 100% reuse** (1× for Vs. UniSystem & PC10, 2× for Vs. DualSystem) | Reuse `Apu` (`NtscRp2a03G` and `NtscRp2a03Rev0` per `U-6169`) and `PULSE_LUT`/`tnd()`. For Vs. DualSystem, feed both boards' Q15 stems into a board-level stereo/mono arcade resampler; for PC10, gate the Q15 stem with `SNDMASK` (`U-6183`) on the `3.78 GHz` exact integer audio grid (`78,750` ticks per 48 kHz sample). |
| [top-nes](../../../crates/top-nes/Cargo.toml) `Cargo.toml:1–27`, `src/cpu.rs:1–100`, `src/profile.rs:1–313`, `src/joy.rs:1–80` (`layer = "family"`) | `RicohCpu`, `PowerOnRamPattern`, `NesConfig`, `JoyPortsState`, expansion audio | **Direct reuse + extraction target** | Reuse `RicohCpu::Rp2a03` and `PowerOnRamPattern`. Add `top-ppu` to `top-nes/Cargo.toml` (`deps`) and extract board-agnostic `DmaArbiter` and `PpuRegs` from `top-core/src/nes/` into `top-nes` so `top-arcade-nes` shares them via `contains = ["top-nes"]`. Keep `NesConsoleProfile` retail-only (`0..=5` frozen). |
| [top-core::nes](../../../crates/top-core/src/nes/dma.rs) `dma.rs:1–120`, `ppu_regs.rs:1–120`, `board.rs:1–120`, `machine.rs:1–160` | Retail `System<Nes>` assembly, `DmaArbiter`, `PpuRegs`, closed `NesBoard` | **Extract shared DMA/PPU helpers down to `top-nes`; keep `System<Nes>` unchanged** | `DmaArbiter` (`dma.rs`) currently imports `super::{NesBoard, PpuRegs, JoyPortsState}`. Abstract its bus callback behind a static trait (`DmaHost`) inside `top-nes` so both `top-core::nes` (retail NES) and `top-arcade-nes` (Vs./PC10) execute the exact same cycle-exact OAM/DMC arbitration, repeated-read strobes, and `$4000–$401F` split-register decode. |
| [top-cart::nes](../../../crates/top-cart/src/nes/board.rs) `board.rs:1–160`, `container.rs:46–51,263–267,355–359`, `mmc1.rs`, `mmc3.rs`, `discrete.rs`, `tier2/sunsoft3.rs`, `tier2.rs:130,689` (`layer = "chip"`) | `NesBoardTrait`, container parsers, NROM/UNROM/CNROM/MMC1/MMC3/DxROM(206)/Sunsoft-3(67)/VRC1(75) | **Direct reuse of mapper implementations + 2 additions** | Reuse `NromCart`, `DiscreteBoard` (2/3), `Mmc1Board` (1), `Mmc3Board` (4 & `Mmc3Revision::DxRom` 206), `Tier2Board` (`Sunsoft-3` 67, `VRC1` 75). Add `Mapper 99` (plus 40 KiB *Vs. Gumshoe* PRG bank hook) and `Mapper 151` (4-screen `VRC1`), plus a thin `VsBoardWrapper` in `top-arcade-nes` supplying 4-screen CIRAM, `$6000–$7FFF` onboard/shared RAM, and optional `$5000–$5FFF` protection ASICs (`U-6174`, `U-6175`). Keep `container.rs`/`loader.rs` refusing Vs./PC10 headers in retail `System<Nes>`. |
| [top-z80](../../../crates/top-z80/src/engine.rs) `engine.rs:1–120`, `lib.rs`, `state.rs` (`layer = "chip"`) | Cycle-exact Zilog Z80 core (already used by `top-arcade-frogger` and `top-arcade-system32`) | **Direct 100% reuse** for PlayChoice-10 4.0 MHz supervisor CPU | None. Wire Z80 memory (`0000–3FFF` BIOS, `8000–8FFF` RAM, `9000–97FF` VRAM, `C000–DFFF` `INST-ROM`, `E000–EFFF` `RP5H01`), I/O latches, and negative-edge NMI (`top-z80` §7.2 already implements NMI cleanly). |
| [top-arcade](../../../crates/top-arcade/src/driver.rs) `driver.rs:9–78`, `cabinet.rs:7–128`, `video.rs:1–32`, `romset.rs:1–120`, `nvram.rs` (`layer = "family"`) | `BoardId`, `DriverInfo`, `CabinetInput`, `DipBank`, `ScreenSpec`, `RomSetDef`, `RegionId` | **Extend with NES-arcade boards, sets, and dual-screen metadata** | Append `BoardId::{VsUniSystem, VsDualSystem, PlayChoice10}`. Add `romset/vsnes.rs` and `romset/playch10.rs` (using `RegionId::Other` for DualSystem Slave PRG/CHR, PC10 BIOS/char/color PROMs, `INST-ROM`, and `RP5H01` security PROM). Extend `ScreenSpec` or `DriverInfo` with an optional secondary `ScreenSpec` (`aux_screen: Option<ScreenSpec>`) so single-screen boards stay unchanged. Note `CabinetInput` already supports 4 players (`players: [PlayerInput; 4]`) and 4 coin chutes (`COIN1..4`), directly covering 4-player Vs. DualSystem! |
| [top-machine-arcade](../../../crates/top-machine-arcade/src/drivers/mod.rs) `drivers/mod.rs:1–248`, `run.rs:1–250`, `state.rs:1–160` (`layer = "machine"`) | Closed `ArcadeMachine`, `REGISTRY`, `Sink`, `Parameters`, `ARC0` state adapter | **Extend closed dispatch, dual-screen sink, and multi-CPU continuations** | Add `VsUniSystem`, `VsDualSystem`, `PlayChoice10` arms to `ArcadeMachine`, `DriverConfig`, `from_game`, and `state.rs`. Notice `Parameters::banks: [u8; 3]` (`state.rs:41`) already holds up to 3 DIP banks (sufficient for 1-bank Vs. UniSystem and 2-bank Vs. DualSystem / PC10!). Extend `Sink` (`drivers/mod.rs:107–117`) with a defaulted `fn secondary_frame(&mut self, _tick: u64, _pixels: &[u32]) {}` so existing single-screen drivers need zero edits. Add `rp2a03` continuation digest alongside `z80_continuations()` in `Parameters::continuations`. |
| [top-session::arcade](../../../crates/top-session/src/arcade/mod.rs) `mod.rs:1–500`, `devices.rs:1–120`, and [top-runtime::family::arcade](../../../crates/top-runtime/src/family/arcade.rs) `arcade.rs:1–120` | `ArcadeSession`, `Output`, JAMMA/driving `DeviceControls`, set launch, save attachment | **Extend dual-screen presentation, light gun, PC10 panel buttons, and multi-slot sets** | Wire `CoreSession::aux` (`AuxBank`, [ADR-0078](../../adr/0078-auxiliary-screen-parts.md)) for PlayChoice-10 dual-monitor mode; add `arcade.dual_screen` (`side-by-side`, `stacked`, `screen1`, `screen2`) presentation option in `locales/<lang>/arcade.ftl` for Vs. DualSystem (preserving independent per-screen canonical buffers). Add `ARCADE_ZAPPER` pointer control (`ADR-0065`) and `PC10_CABINET` actions (`channel_select`, `enter`, `game_reset`, `game_select`) in `devices.rs`. Support 4-player `players()` count for `VsDualSystem` (`mod.rs:235–240`). |

### 2.2 Dependency graph (verified against `tools/arch_lint.py`)

```text
top-runtime, top-session, top-content -> top-systems (assembly facade)
top-systems -> top-machine-arcade, top-core

top-core           -> top-nes, top-6502, top-ppu, top-apu, top-cart, ...
top-machine-arcade -> top-core, top-arcade, top-arcade-nes, ...

top-nes (family)        -> top-6502, top-ppu, top-apu, top-cart, top-io,
                           top-ay, top-ym2413
top-arcade-nes (family) -> contains = ["top-nes"]
                        -> deps = ["top-6502", "top-ppu", "top-apu",
                                   "top-z80", "top-cart", "top-audio"]
```

This satisfies every `tools/arch_lint.py` invariant:
- `top-6502`, `top-ppu`, `top-apu`, `top-z80`, and `top-cart` stay pure
  `layer = "chip"` crates with zero chip-to-chip edges.
- `top-arcade-nes` is a `layer = "family"` crate (`#![no_std]`,
  `#![forbid(unsafe_code)]`, `#![deny(clippy::float_arithmetic)]`) that never
  imports `top-core` or `top-machine-arcade`, and declares `contains = ["top-nes"]`
  solely because Vs. System and PlayChoice-10 physically contain NES hardware.
- `top-machine-arcade` joins `top-arcade` and `top-arcade-nes` without adding
  any NES-arcade dependency to `top-arcade` itself.

### 2.3 Shared extraction order (`R0 -> R2`)

1. **R0 — Freeze retail NES witnesses.** Confirm existing `top-core::nes` DMA,
   PPU, mapper, and `NESV` v1 / `AUD1` tests plus `schemas/nes.lock` and
   `standalone_ids` pass unchanged as the regression baseline.
2. **R1 — Extract `DmaArbiter` and `PpuRegs` into `top-nes`.** Move
   `crates/top-core/src/nes/dma.rs` (parameterized over a zero-cost static
   `DmaHost` trait) and the `PpuRegs` `MemBlock` + `PpuBus` shell into
   `crates/top-nes/src/`, re-exporting them for `top-core::nes`. Verify zero
   changes to `System<Nes>` behaviour, timings, or savestate bytes.
3. **R2 — Parameterize `top-ppu` for RGB PPUs.** Add `PpuRevision::{Rp2c03b,
   Rp2c03g, Rp2c04_0001..0004, Rc2c05_01..05}` with `has_odd_frame_skip()`,
   `swaps_ctrl_mask()`, and `status_id()`, plus unit tests in `top-ppu`
   proving: (a) 89,342-dot constant frame length on odd rendering frames for
   RGB PPUs vs 89,341 on `Rp2c02g`, (b) `$2000`/`$2001` swap on `Rc2c05_01..04`,
   (c) `$2002` ID mask on `Rc2c05_02..04` preserving `VBlank`/`Sprite0`/`Overflow`,
   and (d) zero changes to `PpuState` serialization or existing `Rp2c02g` tests.

## 3. Arcade integration

### 3.1 ROM sets, BIOS, and multi-slot cartridge mounting

**Audit:** `crates/top-arcade/src/romset.rs:17–120`,
`crates/top-content/src/arcade/mod.rs`, and
`crates/top-runtime/src/family/arcade.rs` already support parent/clone
inheritance, `bios_sets`, `device_sets`, ZIP/7z/directory probing, and
hash-addressed `LoadedRegions` assembly (ADR-0075 §3).

1. **Vs. UniSystem sets (`top-arcade/src/romset/vsnes.rs`):** Declare
   verified MAME-compatible ROM sets (e.g., `suprmrio`, `vsgshoe`, `vsgradus`,
   `goonies`, `rbibb`, `tkoboxng`, `supxevs`, `vsfzone`, `vscastle`, `duckhunt`,
   `hogalley`) using `RegionId::MainCpu` (PRG-ROM, including 40 KiB layouts for
   *Vs. Gumshoe*) and `RegionId::Graphics` (CHR-ROM). Per-set immutable
   metadata in `drivers/vs_unisystem.rs` binds: PPU revision (`RP2C03`/`RP2C04`
   variant/`RC2C05` variant), mapper/board kind, protection sub-board kind,
   player port swap (`$4016` vs `$4017` for P1), Start/Select button wiring,
   Zapper attachment, and DIP bank declarations.
2. **Vs. DualSystem sets (`top-arcade/src/romset/vsnes.rs`):** Declare Master
   PRG/CHR in `RegionId::MainCpu` / `RegionId::Graphics` and Slave PRG/CHR in
   distinct `RegionId::Other(1)` / `RegionId::Other(2)` regions (e.g.,
   `wrecking`, `balonfgt`, `vstennis`, `vsbball`, `vsmahjng`, `iceclmbj`,
   `bnglngby`, `vspinbal`). Each side binds its own PPU revision and 8-bit DIP
   bank.
3. **PlayChoice-10 BIOS & 10-slot mounting (`top-arcade/src/romset/playch10.rs`):**
   - Declare `playch10` (dual-monitor BIOS, `16 KiB` Z80 BIOS + `8 KiB` char
     ROM + 3× `82S129` colour PROMs) and the single-monitor BIOS revision as
     auxiliary `bios_sets` (never selectable as standalone games without a
     diagnostic set; never bundle firmware bytes).
   - Each `pc_*` game set (e.g., `pc_smb`, `pc_duckh`, `pc_tenis`, `pc_miket`,
     `pc_cntra`, `pc_rnatk`) declares `bios_sets: &["playch10"]`, NES PRG/CHR,
     `RegionId::Other(10)` (`8 KiB` `INST-ROM`), and `RegionId::Other(11)`
     (`RP5H01` security PROM data).
   - **Single-set vs multi-slot launch:** Opening a single MAME `pc_*` set
     mounts that cartridge in slot 0 alongside `playch10` BIOS (slots `1..=9`
     unpopulated, matching MAME's default launch). Extend `ArcadeSession` with
     an optional multi-slot cabinet configuration (`pc10_slots: [Option<LoadedRegions>; 10]`)
     so players can populate up to 10 verified `pc_*` sets in one cabinet and
     switch games live via `Channel Select` + `Enter` without restarting!

### 3.2 Cabinet controls, DIP banks, and saves

- **Vs. UniSystem:** 1× 8-bit `DipBank` (DIP 1–2 on `$4016.3..4`, DIP 3–8 on
  `$4017.2..7`), 2 players (mapping `CabinetInput::players[0..2]` through the
  set's P1/P2 port-swap and Start/Select wiring), `COIN1`/`COIN2`/`SERVICE1`,
  and optional `ARCADE_ZAPPER` pointer + trigger device (emitting the 8-bit
  serial shift stream on `$4016.0` or `$4017.0`, `U-6168`).
- **Vs. DualSystem:** 2× 8-bit `DipBank`s (Master bank 0, Slave bank 1),
  4 players (`players[0..2]` on Master, `players[2..4]` on Slave), `COIN1..4`,
  `SERVICE1`/`SERVICE2` (`CabinetSwitches` already has all 4 coins and 2
  service switches in `top-arcade/src/cabinet.rs:29–37`!).
- **PlayChoice-10:** 2× 8-bit `DipBank`s (coinage, timer duration, bonus time,
  cabinet monitor type), 2 NES players (`A`, `B`, D-pad, `Start`, `Select`),
  retail-compatible optional Zapper (`$4017` bits 3–4), and PC10 cabinet
  actions (`Channel Select`, `Enter`, `Reset`, `Game Select`, `Coin 1/2`,
  `Service`, `Test`).
- **Persistent saves:** Vs. System has no standard battery-backed NVRAM on the
  base board (`nvram: &[]`; any battery-equipped cart board declares its exact
  `BatterySram` size). PlayChoice-10 declares optional retained Z80 RAM (`8W`
  if confirmed battery-backed in `U-6183`) and per-slot NES cartridge battery
  SRAM (e.g., *The Legend of Zelda* / *Mike Tyson's Punch-Out!!* if any PC10
  cart carries battery SRAM), keyed by slot/content digest under
  [ADR-0070](../../adr/0070-save-media.md).

## 4. Scheduling, dual-screen presentation, and state identity

### 4.1 Exact rational tick grids (`DomainId::Arcade`)

| Board | `ClockRatio` (Hz) | CPU / PPU / APU / Z80 intervals (ticks) | 48 kHz audio interval | `u64::MAX` horizon |
|---|---|---|---|---|
| **Vs. UniSystem** | `472_500_000 / 11` (`≈ 42.955 MHz`) | `RP2A03` CPU: `24`, PPU dot: `8`, APU: `48`, Frame (`89,342` dots): `714,736` | Exact rational `39,375 / 44` ticks (reuses `top-apu::Resampler` directly!) | `≈ 13,608` years |
| **Vs. DualSystem** | `472_500_000 / 11` (`≈ 42.955 MHz`) | Both `RP2A03` CPUs: `24`, Both PPUs: `8`, Both APUs: `48`, Frame: `714,736` | Exact rational `39,375 / 44` ticks (dual stems mixed into stereo or mono) | `≈ 13,608` years |
| **PlayChoice-10** | `3_780_000_000 / 1` (`3.78 GHz` exact integer) | Z80 T-state (`4 MHz`): **`945`**, NES half-master: **`88`**, PPU dot: **`704`**, `RP2A03` CPU: **`2,112`**, APU: **`4,224`**, NES Frame: `62,896,768` | **Exact integer `78,750` ticks** (zero fractional phase remainder!) | `≈ 154.6` years |

**Intra-tick tie order (exclusive cuts):**
- **Vs. UniSystem:** Identical to retail `System<Nes>` (`ADR-0029 §4`):
  (0) exclusive cut / host events, (1) audio integration, (2) PPU dot edge,
  (3) APU & mapper `M2` tick, (4) DMA arbiter & `RP2A03` CPU `sample`/`effect`/`complete`,
  (5) post-strobe IRQ/NMI settle.
- **Vs. DualSystem:** Deterministic Master-before-Slave ordering at equal ticks:
  (0) exclusive cut / host events, (1) dual-APU audio integration & watchdog
  tick, (2) Master PPU dot then Slave PPU dot, (3) Master APU/`M2` then Slave
  APU/`M2`, (4) Master DMA/CPU then Slave DMA/CPU (so a Master `$4016.2` write
  updating shared-RAM ownership or `$4016.1` asserting Slave `/IRQ` at tick `t`
  is deterministically ordered before Slave's next legal sample edge; `U-6166`,
  `U-6167`), (5) post-strobe cross-IRQ & NMI settle.
- **PlayChoice-10:** (0) exclusive cut / host events, (1) 48 kHz audio closure
  (with `SNDMASK` gate), (2) Z80 periodic NMI / menu video scanline timer &
  `RP2C03B` dot edge (if `NESRST` released), (3) `RP2A03` APU & cart `M2` tick,
  (4) `RP2A03` DMA/CPU cycle (if `NESRST` released) and Z80 M-cycle/T-state
  (latch writes to `NESRST`/`CSEL0..3`/`DISPMASK`/`SNDMASK`/`RP5H01` take
  effect for subsequent edges strictly after `t`), (5) post-strobe settle.

### 4.2 Dual-screen and dual-board presentation contract

Existing `top-machine-arcade/src/drivers/mod.rs:107–117` (`Sink::frame`) and
`top-session/src/arcade/mod.rs:163–195` (`Output`) model only one screen.
NES-arcade requires two distinct dual-screen presentation models that fit
TopEmu's existing video ADRs cleanly:

1. **Vs. DualSystem — Synchronous twin gameplay monitors (`ADR-0063 §2`):**
   - Both `RP2C0x` PPUs produce `256 × 240` RGB frames at the exact same
     `60.098478 Hz` rate (`714,736` ticks/frame). Neither screen is an
     "auxiliary" status display: players 1/2 play on Monitor A and players 3/4
     play on Monitor B.
   - Core emits both screens cleanly through `Sink::frame` (Screen A, Master)
     and `Sink::secondary_frame` (Screen B, Slave) — never packing two screens
     into one core raster buffer.
   - `ArcadeSession` holds both `256 × 240` RGB frames in memory (so pausing,
     rewinding, or changing layout updates the picture without advancing the
     machine), hashes both independently (`VMV1`-style canonical twin digest
     per [ADR-0063 §2.3](../../adr/0063-video-frame-contract-views-interlace-rasters.md#2-views)),
     and exposes a live `FinalPresentation` option `arcade.dual_screen`
     (`side-by-side` default `512 × 240`, `stacked` `256 × 480`, `screen1`,
     `screen2`) in `locales/<lang>/arcade.ftl`.
2. **PlayChoice-10 — Primary gameplay CRT + secondary Z80 menu CRT (`ADR-0078`):**
   - **Dual-monitor cabinet:** The `RP2C03B` NES game screen (`256 × 240`,
     blanked when `DISPMASK` active) drives `VideoOut::Software` (main
     `FrameRef`), while the Z80 instruction/menu screen (`256 × 224` `Rgb888`
     rendered via the `82S129` colour PROMs) is exposed via `CoreSession::aux`
     using `top-session::aux_screen::AuxBank` ([ADR-0078 §§3, 6](../../adr/0078-auxiliary-screen-parts.md))
     at `DevicePath::CONSOLE` (producing its own canonical `AUX1` digest).
     In addition, `ArcadeSession` can offer a host-only `FinalPresentation`
     stacked/side-by-side convenience layout when the host desktop does not yet
     render `AuxPlacement::Side` (`ADR-0078 §8` step 3).
   - **Single-monitor cabinet:** The hardware RGB multiplexer controlled by the
     Z80's display-select / `DISPMASK` latch directly selects whether `RP2C03B`
     or the Z80 menu video generator drives the single main `VideoOut::Software`
     surface; `CoreSession::aux()` returns `None` (`U-6180`, `U-6183`).

### 4.3 Savestate paths and identity (`schemas/arcade.lock`)

Extend `ArcadeMachine`, `DriverConfig`, and `top-machine-arcade/src/state.rs`
under ADR-0075 §2 (`ARCD` machine tag, `ARC0` header at `[0, 0, 0, 0]`):

| Path (trailing zeros omitted) | Vs. UniSystem | Vs. DualSystem | PlayChoice-10 |
|---|---|---|---|
| `0` | `ARCD` / `ARC0` (board ID, tick, DIP bank 0) | `ARCD` / `ARC0` (board ID, tick, DIP bank 0) | `ARCD` / `ARC0` (board ID, tick, DIP bank 0) |
| `1` | Board scalars, DIPs, coin/watchdog/Zapper latches, 2 KiB WRAM, 2 KiB `$6000` RAM | Board scalars, DIP bank 1, shared 2 KiB RAM, RAM owner, cross-IRQ latches, watchdog | Board scalars, DIP bank 1, `74LS259` latches, Z80 NMI/timer state, active slot index, 4 KiB Z80 RAM, 2 KiB menu VRAM |
| `2` | `RP2A03` CPU (`top-6502`), `DmaArbiter`, `Apu`, `Resampler` | Master `RP2A03` CPU, `DmaArbiter`, `Apu`, local 2 KiB WRAM | `top-z80` CPU state (`z80_continuations`) |
| `3` | `top-ppu` `PpuState`, 4 KiB CIRAM, OAM, palette | Master `top-ppu` `PpuState`, 4 KiB CIRAM, OAM, palette | `RP2A03` CPU, `DmaArbiter`, `Apu`, 2 KiB WRAM, gated resampler |
| `4` | Cartridge mapper state + optional protection ASIC | Slave `RP2A03` CPU, `DmaArbiter`, `Apu`, local 2 KiB WRAM | `top-ppu` `PpuState` (`RP2C03B`), 2 KiB CIRAM, OAM, palette |
| `5` | — | Slave `top-ppu` `PpuState`, 4 KiB CIRAM, OAM, palette | Active & populated slot cartridge mappers (`0..10`) + `RP5H01` security PROM states |
| `6` | — | Master & Slave mapper states + dual-audio resampler | — |

Assign unique 4-byte chunk tags at implementation (e.g., `AVSU`, `AVSD`,
`APC0` prefixes), append layouts to `schemas/arcade.lock` (shared chip layouts
stay in `schemas/shared.lock`), and extend
`crates/top-systems/tests/standalone_ids/arcade.rs`. Bind board epoch, CPU
continuation digests (`rp2a03` + `z80` for PC10), clock grid, PPU revision(s),
cabinet wiring (port swap / Zapper / monitor mode), DIP banks, and assembled
region digest into the machine fingerprint.

## 5. Milestones and acceptance

```text
R0 -> R1 (top-nes DMA/PPU extraction) -> R2 (top-ppu RGB PPU variants)
R2 + Mapper 99 + top-arcade-nes + Vs. UniSystem driver -> M0 -> M1
M1 + RC2C05 + Mappers 151/206/67/1/2/4 + Protection ASICs + Vs. Zapper -> M2
M1 + Dual board + Shared RAM + Cross-IRQ + ADR-0063 dual screen -> M3 (Vs. DualSystem)
R2 + top-z80 + Menu video + RP5H01 + 10-slot backplane + ADR-0078 aux -> M4 -> M5 (PlayChoice-10)
M2 + M3 + M5 -> M6 (verification, debugger, savestate/rewind hardening)
```

| Done | Stage | Work and exit evidence |
|---|---|---|
| [ ] | R0–R2 | Retail `System<Nes>` tests, `NESV` v1, `AUD1`, and `schemas/nes.lock` unchanged. `top-ppu` unit tests verify 89,342-dot RGB frame length, `RC2C05` `$2000`/`$2001` swap, and `$2002` ID mask. |
| [ ] | M0 synthetic Vs. UniSystem | Project-authored 6502 test ROM boots on `vs_unisystem` (`RP2C03B` & `RP2C04-0001..0004`), verifies 4-screen CIRAM, `$6000–$7FFF` 2 KiB RAM mirroring, `$4016`/`$4017` DIP/coin/service reads, `$4020` coin counter, RGB emphasis white-out, and deterministic savestate round-trip in CI without commercial ROMs. |
| [ ] | M1 first Vs. UniSystem games | Owner verification on `suprmrio` (Mapper 99, `RP2C04-0004`, swapped P1/P2 controls) and `vsgshoe` (Mapper 99 40 KiB PRG `$4016.2` bank switch + Vs. Zapper): attract, coin insert, Start, playable interval, accurate RGB colours. |
| [ ] | M2 full Vs. UniSystem coverage | Verify `RC2C05-02..04` (`$2000`/`$2001` swap + `$2002` ID), Mapper 151 (`vsgradus` / `goonies`), Mapper 206 + protection (`rbibb`, `tkoboxng`, `supxevs`), Mapper 67 (`vsfzone`), MMC1/UNROM/MMC3 (`vscastle`, `vstopgun`), and serial Vs. Zapper (`duckhunt`, `hogalley`). |
| [ ] | M3 Vs. DualSystem | Synthetic dual-6502 test ROM proves Master/Slave `$6000–$7FFF` RAM handoff (`$4016.2`), cross-CPU `/IRQ` (`$4016.1`), CPU ID bit `$4016.7`, watchdog reset, and split-run invariance. Owner verification on `wrecking`, `balonfgt`, and `vstennis` with both monitors active (`side-by-side` / `stacked` / per-screen views) and dual audio. |
| [ ] | M4 synthetic PlayChoice-10 | Project-authored Z80 + 6502 + synthetic `INST-ROM` / `RP5H01` fixture proves `3.78 GHz` exact integer grid, Z80 `4.0 MHz` + NMI timer, `74LS259` latches (`CSEL0..3`, `NESRST`, `DISPMASK`, `SNDMASK`), `RP5H01` serial clocking, menu tilemap + `82S129` colour PROM rendering, and `AuxTap` (`AUX1`) output in CI without commercial ROMs. |
| [ ] | M5 PlayChoice-10 BIOS & games | Owner verification with real `playch10` dual-monitor and single-monitor BIOS + `pc_smb`, `pc_duckh` (retail-style Zapper), and multi-slot switching (2+ slots populated via `Channel Select` + `Enter`): boot menu, coin countdown timer, game launch, soft `Reset`, timer expiry (`NESRST`/`SNDMASK`/`DISPMASK`), and slot switching. |
| [ ] | M6 hardening & inspection | Rewind/restore bit-exactness across mid-DMA, mid-shared-RAM handoff, and mid-slot-switch cuts; family debugger inspection views; `schemas/arcade.lock` and `standalone_ids/arcade.rs` witnesses green on GitHub Actions. |

## 6. Verification, debugger extensions, and execution profiles

- **CI without media:** Every milestone includes project-authored synthetic
  6502 and Z80 test programs exercising every hardware boundary (RGB emphasis,
  `RC2C05` swap/ID, 4-screen CIRAM, Mapper 99 / Gumshoe PRG switch, DualSystem
  shared-RAM contention and cross-IRQ, PC10 Z80 latches, `RP5H01` counter wrap,
  `NESRST`, and single/dual monitor modes) with split-cut determinism assertions
  (`t - 1 / t / t + 1`) and corrupt-savestate rejection tests.
- **Owner media verification:** Record MAME set name, SHA-1/CRC32 digests,
  PPU revision, DIP banks, cabinet wiring, input log, and frame/audio digests;
  never commit ROMs, BIOSes, `INST-ROM`s, or security PROM bytes.
- **Family debugger extensions (`AGENTS.md`):** Place Vs. System (PPU variant,
  RGB palette viewer, DualSystem Master/Slave RAM owner & IRQ lines, watchdog
  counter) and PlayChoice-10 (Z80 supervisor registers, `74LS259` latch bits,
  active slot `0..9`, `RP5H01` counter/output, menu tilemap viewer) inspection
  commands in `crates/top-host-api/src/debug/family/arcade.rs`, never on common
  `Probe` or `WorkspaceCommand`. Put UI strings in `locales/<lang>/arcade.ftl`
  and run `tools/i18n/sync.py lock` and `tools/i18n/sync.py lint`.
- **Execution profiles ([VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md), [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md)):**
  Offer **Exact** only at launch. A 1.79 MHz `RP2A03` + 4.0 MHz Z80 easily
  targets full speed in Exact on ordinary hardware (matching retail `System<Nes>`
  and `Frogger`). Never substitute PlayChoice-10 BIOS HLE, bypassed `RP5H01`
  checks, or title-keyed control/protection hacks. Any future optimization
  (such as event-horizon batching between idle Z80 NMI ticks and `RP2A03` when
  `NESRST` is released) must be derived from the Exact model, guarded, and
  proved bit-identical against Exact.
