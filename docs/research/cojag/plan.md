<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari CoJag implementation plan

- 2026-12-29 · Arcade driver `cojag` · [hardware study](README.md)
- [U-6130..U-6159](../../unknowns/RANGES.md) · Reuse audit against
  [`main` at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d).
  Crate paths and line numbers below refer to that revision under `crates/`.
- This plan allocates no board ID, chip tag, source ID or Cargo dependency.
  All CoJag execution, HDD streaming, lightgun and speed claims remain **unverified**.

**Shortest route.** CoJag's shortest honest path to a running commercial cabinet starts with the **MC68EC020** board (`area51a` / `area51t`) before the **IDT 79R3041** board, because `top-m68020` already models the exact MC68EC020 CPU (24-bit address bus, 32-bit data bus, dynamic sizing, IPL/IACK) whereas `top-r3000` is currently PlayStation-specific little-endian CW33300 and needs big-endian + R3041 generalization. In parallel, `fishfren` / `freezeat` on R3041 ROM-board hardware need no IDE/CHD stack at all once R3041 CPU support lands, providing an orthogonal bring-up path that decouples R3041 validation from IDE/HDD validation.

## 1. Decisions and ownership

| # | Proposal | Reason |
|---|---|---|
| D1 | Append one `BoardId::Cojag`, driver key `cojag`, in `top-arcade` / `top-machine-arcade`, with a closed board-variant config (`M68ec020Hdd`, `R3041Hdd`, `R3041Rom`). | [ADR-0075 §§1–3](../../adr/0075-arcade-family.md) owns Arcade dispatch, library lookup, time and set assembly; one driver avoids duplicating TOM/JERRY/IDE/lightgun plumbing across 68EC020 and R3041 boards while binding variant in `Parameters`. |
| D2 | Create a kernel-free family crate `top-arcade-cojag` and a reusable chip crate `top-ata` (ATA-1/2 drive + `VT83C461` 32-bit PIO bridge). Reuse `top-tom`, `top-jerry`, `top-jrisc`, `top-m68020`, and generalized `top-r3000` directly. | Follows ADR-0075 §1 layering (no machine-to-machine edge, no `top-core` edge below `top-machine-arcade`). `top-ata` also serves future IDE arcade/console boards. |
| D3 | Use `ClockRatio::new(81_900_000_000, 1)` on `DomainId::Arcade`. | Divides all five CoJag/host clocks with zero remainder (§4): 26 MHz TOM/JERRY (3,150 ticks), 25 MHz 68EC020 (3,276), 20 MHz R3041 (4,095), exact NTSC 4× colorburst `315/22 MHz` VCLK (5,720; half-rate 11,440), and 48 kHz PCM (1,706,250), with a 7.14-year `u64` span. |
| D4 | Keep `top-core/src/jag` retail savestate identity untouched; extract shared Jaguar chipset bus/arbiter helpers only after freezing retail Jaguar witnesses (R0). | Preserves `schemas/jag.lock` and standalone Jaguar IDs while avoiding drift between retail Jaguar and CoJag TOM/JERRY behaviour. |
| D5 | Never patch ROMs for *Maximum Force* / *Duo* protection or install per-game MAME speedup hooks. | Enforces [VISION](../../VISION.md), [CLEAN-ROOM](../../process/CLEAN-ROOM.md) and [HACKS](../../process/HACKS.md). Keep protection-bearing sets inventory-only until `U-6140` is resolved or an explicit, registered hack is approved. |

## 2. Reuse audit and extraction order

### 2.1. Exact audit of existing crates on `main`

| Crate / module (audited lines) | Reuse verdict | Findings, exact gaps and required changes |
|---|---|---|
| [`top-tom`](../../../crates/top-tom/src/lib.rs) `op.rs:913–915`, `raster.rs:35,285,355–375,690–715`, `blitter.rs:1–180`, `colour.rs` | **Direct reuse** (minor check) | `op.rs:913–915` computes `link()` as `(self.cursor & 0xc0_0000) \| (((phrase >> 24) & 0x7ffff) << 3)` — already preserves upper 24-bit DRAM bits with no 2 MiB mirror! `blitter.rs` uses 24-bit phrase addresses and `colour.rs` handles CRY16/RGB16/RGB24/VARMOD cleanly. Crucially, `raster.rs:690` (`tick(at, period, video)`) and `raster.rs:355` (`tick_pit()`) are **already separate methods**, so CoJag can clock `tick` on `14.318181 MHz` `VCLK` and `tick_pit` on `26 MHz` `PCLK` independently. Do **not** call `advance_quiet_clocks` (`raster.rs:370`), which assumes `VCLK == PCLK`. `LPH`/`LPV` (`raster.rs:285`) return 0, which matches CoJag using external `GPIO2` gun latches instead. |
| [`top-jerry`](../../../crates/top-jerry/src/lib.rs) `lib.rs:1–250`, `peripheral.rs:17,184–354`, `serial.rs` | **Direct reuse** (verify `EINT0`) | Already models `JPIT1–4`, `CLK1–3`, `JINTCTRL` (including `EINT0` source 0), `ASIDATA`/`ASICTRL`/`ASICLK`, `ChipSelect` GPIO0–5 decodes, and I²S serial `L_DAC`/`R_DAC`/`SCLK`/`SMODE` (`StereoBox` compatible). Verify `EINT0` level vs rising-edge latching and `DINT` → GPU IRQ1 propagation for CoJag's `VT83C461` IDE IRQ (`U-2850`, `U-6139`). |
| [`top-jrisc`](../../../crates/top-jrisc/src/lib.rs) `cpu/ports.rs:14–180`, `cpu.rs` | **Direct reuse** | Models both `Variant::Gpu` (4 KiB SRAM, `G_HIDATA`) and `Variant::Dsp` (8 KiB SRAM, 40-bit MAC, `D_MOD`). `ports.rs:23–66` **already exposes 32-bit `read_local` and `write_local`** (including GPU `+0x8000` write-only alias `F0A000–F0BFFF`), matching CoJag's 32-bit host bus (`MEMCON1.CPU32 = 1`). Cycle-accurate delay-slot and `old_bank` handling (`ports.rs:88`) eliminates MAME's `branch_hack`. |
| [`top-core/src/jag`](../../../crates/top-core/src/jag/board.rs) `board.rs:38–39,176–239`, `bus/arbiter.rs:14,29–96,504–545,908`, `tom.rs:101–109,72–79`, `jerry.rs:124–156`, `machine.rs:106–116` | **Reference only / extractable arbiter** | Tightly coupled to retail Jaguar: (1) `board.rs:38` and `arbiter.rs:520,908` hardcode `DRAM_MASK = 0x1f_ffff` (2 MiB); (2) `board.rs:194–239` and `arbiter.rs:29–42` hardcode retail `Target` (Console ROM, Cart, Butch, Expansion); (3) `arbiter.rs:64–78` hardcodes 16-bit 68000 `CycleReq` and level-2 `$40` IACK; (4) `tom.rs:72,101` hardcodes `DomainId::Jag` and couples `raster.tick` + `raster.tick_pit` in `sample_video`; (5) `jerry.rs:133–147` restricts host writes to `beat.len == 2`; (6) `machine.rs:106` owns `top_m68000::M68000`. Keep retail `top-core/src/jag` untouched for savestate stability; build CoJag's bus/arbiter in `top-arcade-cojag` reusing `top-tom`/`top-jerry`/`top-jrisc` directly, and optionally unify a parameterized `top-jag-bus` later after R0 witnesses. |
| [`top-m68020`](../../../crates/top-m68020/src/lib.rs) `lib.rs:1–134`, `bus.rs:1–200`, `cpu.rs:1–75,196–327`, `cpu/interrupts.rs:110–154` | **Nearly direct reuse** | Models exact **MC68EC020** (24-bit `DRIVEN_ADDRESS_MASK`, 32-bit data bus, dynamic `Port::Byte`/`Word`/`Long` sizing, 256-byte I-cache, `VBR`, `run_with_ipl`, no bus trait coupling). `cpu/interrupts.rs:127–142` supports **both** `autovector_interrupt()` and `vectored_interrupt(data, port)`! Open upstream CD32 items (`cpu.rs:26,37,51,72`: published timing tables `C-21` and general bus-fault recovery `C-17`) benefit CoJag automatically when closed. |
| [`top-psx`](../../../crates/top-psx/src/lib.rs) `lib.rs:1–90` | **No reuse (0%)** | Exclusively PlayStation motherboard peripherals (`map`, `memctl`, `irq`, `dma`, `timers`, `sio0/1`, `pad`, `card`). CoJag must **not** depend on `top-psx`. |
| [`top-r3000`](../../../crates/top-r3000/src/lib.rs) `lib.rs:1–204`, `cop0.rs:29–36,113–165`, `cpu.rs:192,327,455,510–531,715–733,894–902`, `icache.rs:7–10,16–95`, `state.rs:56–66,135` | **Partial reuse — requires R3041 generalization** | Currently PlayStation-specific LSI `CW33300`. Five concrete gaps for CoJag's **IDT 79R3041**: (1) **Endianness**: `cpu.rs:715–733,894–902` hardcodes little-endian `LWL`/`LWR`/`SWL`/`SWR`; R3041 is **big-endian**. (2) **Interrupt lines**: `cop0.rs:29,113` and `state.rs:66` expose a single `irq_line: bool` (`IP2`, bit 10); R3041 needs 6 hardware lines `IP2..IP7` (CoJag TOM uses `IRQ4` / `IP6`, bit 14). (3) **COP0 registers & `PRId`**: `cop0.rs:36,133–165` hardcodes `PRID = 0x0000_0002` and PSX breakpoint regs (`3,5,6,7,9,11`) while trapping `0..=2,4,10`; R3041 needs `PRId = 0x0000_0700` and `BusCtrl` (2), `Config` (3), `Count` (9), `PortSize` (10), `Compare` (11). (4) **Caches**: `icache.rs:7–10` and `cpu.rs:510,531` hardcode 4 KiB I-cache, PSX `0xFFFE_0130` cache control, and no D-cache; R3041 has **2 KiB I-cache + 512 B write-through D-cache** controlled by `SR.IsC`/`SR.SwC` (`U-6133`). (5) **Address translation**: IDT `kuseg` adds `+0x4000_0000` (vs PSX 1:1), and COP2 is absent (null `Coprocessor`). Must preserve PlayStation `Snapshot` savestate compatibility in `schemas/shared.lock` / `schemas/psx.lock` via a separate `R3041` type/state sharing `decode` and ALU/exception core. |
| [`top-arcade`](../../../crates/top-arcade/src/driver.rs) `driver.rs:9–78`, `romset.rs:17–115`, `cabinet.rs:7–55`, `nvram.rs:4–18` | **Extend** | `romset.rs:95–110` **already defines** `ChdKind::HardDisk` and `ChdEntry { region, name, sha1, kind, flags, writable }`! Extensions needed: (1) append `BoardId::Cojag` (`driver.rs:9`); (2) add `NvramKind::Eeprom28c16` (or 2048 B `BatterySram` with `erased: 0xFF`) in `nvram.rs`; (3) add `romset/cojag.rs` recipes (including `LoadOp::Group` for 64-bit 8-way ROM-board interleaving and `LoadOp::Byte32` for 4-way program ROMs); (4) variable-rate field deadline support alongside fixed `frames_at`/`next_frame` (`driver.rs:51–78`) for TOM's programmable raster. |
| [`top-machine-arcade`](../../../crates/top-machine-arcade/src/drivers/mod.rs) `drivers/mod.rs:123–248`, `run.rs:34–246`, `state.rs:24–155` | **Extend** | Add `ArcadeMachine::Cojag(Box<cojag::Cabinet>)`, `DriverConfig::Cojag(...)`, a boot entrypoint accepting optional HDD block media + 2 KiB EEPROM save, and typed `ArcadeExt::arcade_set_cojag_guns` / cabinet volume-button input setters (following `arcade_set_driving_inputs` in `run.rs:230`). Note `Parameters.continuations` (`state.rs:40`) has 2 slots, whereas CoJag has 3 CPUs (host + GPU + DSP) — fold CPU revisions deterministically or widen to 3 slots without breaking existing driver fingerprints. |
| [`top-session/src/arcade`](../../../crates/top-session/src/arcade/mod.rs) `mod.rs:35–200`, `devices.rs:1–134` | **Extend** | Currently supports `JOYSTICK` and `WHEEL` (`DRIVING`), plus 1–2 fixed-size cabinet saves (`NVRAM`, `EEPROM`, `CPS3_*`). Add `LIGHTGUN` device (`ControlKind::Pointer { role: PointerRole::Aim }` + trigger, leveraging existing `top-host-api` `PointerInput`/`GunGeometry`/`HostEventKind::Gun`), route `HostEventKind::Gun` in `ArcadeSession`, expose `VolumeUp`/`VolumeDown` on `ARCADE_CABINET`, add `COJAG_EEPROM` (2 KiB) and `COJAG_HDD_DIF` save IDs, and support TOM's programmable field cadence. |
| [`top-runtime/src/family/arcade.rs`](../../../crates/top-runtime/src/family/arcade.rs) `arcade.rs:40–160` | **Extend** | `set_content` (`arcade.rs:145–160`) currently drops `resolved.disks`! Extend launch handoff to open verified HDD CHDs read-only and attach a per-game `.dif` overlay under `saves/arcade/<set>/` (ADR-0070, ADR-0075 §3), register `LIGHTGUN` on `NATIVE_PORTS`, and declare 2 KiB `AT28C16` EEPROM save. |
| [`top-content`](../../../crates/top-content/src/arcade/mod.rs) `arcade/mod.rs:518–550`, `disc/chd.rs:1–150` & [`top-disc/src/chd.rs`](../../../crates/top-disc/src/chd.rs) `chd.rs:1–150` | **Extract / extend for HDD CHD** | `top-content/src/arcade/mod.rs:518–550` **already** locates `<set>/<name>.chd` / `<parent>/<name>.chd` / `<name>.chd` and verifies CHD header SHA-1! However, `top-content/src/disc/chd.rs` and `top-disc/src/chd.rs` hardcode optical `UNIT = 2448` and `CHT2`/`CHGD` metadata. Add an HDD CHD reader in `top-content/src/hdd/` (wrapping the already-pinned `chd = "=0.4.0"` crate) parsing `GDDD` (`CYLS/HEADS/SECS/BPS`) and `GDID` (ATA IDENTIFY) metadata, streaming 512-byte sectors from compressed/uncompressed CHD v3–v5 hunks, plus a `.dif` copy-on-write overlay persisted through `top-runtime`. |
| [`top-io/src/gun.rs`](../../../crates/top-io/src/gun.rs) `gun.rs:1–200` | **Pattern reference only** | Models Mega Drive Menacer/Justifier TH-pulse protocol; not directly reusable for CoJag's Actel `A1010B` HV-counter latch. Reuse `top-host-api`'s `PointerInput` / `GunGeometry` / `HostEventKind::Gun` contract directly instead (`top-host-api/src/lib.rs:326–354,492`, `controls.rs:78–106`). |

### 2.2. Proposed dependency graph

Arrows denote permitted Cargo dependencies under ADR-0075 §1. No machine-to-machine edge, no `top-core` edge below `top-machine-arcade`, no `chd` crate below `top-content`, and no `top-psx` edge.

~~~text
top-runtime, top-session, top-content -> top-systems (assembly facade)
top-systems -> top-machine-arcade

top-machine-arcade -> top-core, top-arcade, top-arcade-cojag
top-arcade-cojag (family) -> top-tom, top-jerry, top-jrisc,
                             top-m68020, top-r3000, top-ata, top-audio
top-ata (chip/device)     -> top-state (kernel-free ATA-1/2 + VT83C461)
~~~

### 2.3. Extraction and prerequisite order

1. **R0 — Freeze Jaguar, CD32 and PlayStation witnesses.** Before touching `top-r3000` or any shared helper, lock existing PlayStation `top-r3000` single-step/savestate witnesses, CD32 `top-m68020` witnesses, and retail Jaguar `top-tom`/`top-jerry`/`top-jrisc` witnesses so zero regressions can slip in.
2. **R1 — Extract `top-ata` + `top-content` HDD CHD / `.dif` overlay.**
   - Define a kernel-free `BlockStorage` trait (in `top-ata` or `top-bus`) providing deterministic read-only base sector reads (`lba`, 512 bytes), geometry (`cylinders, heads, sectors`), optional 512-byte `IDENTIFY` template, and an in-memory dirty-sector map (`BTreeMap<u32, [u8; 512]>`) serialized into savestates and flushed as a `.dif` overlay under ADR-0070.
   - Implement ATA-1/ATA-2 task-file FSM (`IDENTIFY DEVICE`, `READ SECTORS`, `READ MULTIPLE`, `WRITE SECTORS`, `SET MULTIPLE MODE`, `SET FEATURES`, `INITIALIZE DEVICE PARAMETERS`, `RECALIBRATE`, `SEEK`, `EXECUTE DEVICE DIAGNOSTIC`) plus the **VIA `VT83C461`** 32-bit PIO + 16-byte config-register wrapper.
   - Extend `top-content` with HDD CHD v3–v5 hunk decoding (`GDDD`/`GDID` metadata, hunk CRC verification, read-only base file) and wire `resolved.disks` through `top-runtime/src/family/arcade.rs`.
3. **R2 — Generalize `top-r3000` for IDT `79R3041` (big-endian).**
   - Extract shared MIPS-I `decode`, ALU, multiply/divide, and exception helpers inside `top-r3000` without modifying PSX `Cpu`/`Snapshot` layout (`schemas/shared.lock` untouched).
   - Add `R3041` variant (or `r3041` module in `top-r3000`): big-endian `LWL`/`LWR`/`SWL`/`SWR` and `Bus` conventions, 6-bit hardware IRQ mask (`IP2..IP7`), `PRId = 0x0700`, R3041 COP0 registers (`BusCtrl`, `Config`, `Count`, `PortSize`, `Compare`), 2 KiB I-cache + 512 B write-through D-cache (`SR.IsC`/`SR.SwC`), IDT `kuseg` `+0x4000_0000` translation, and disabled COP2.
   - Validate with synthetic big-endian MIPS-I unit vectors (aligned/unaligned loads/stores, delay-slot exceptions, `Count`/`Compare` and `IP6` interrupts, cache isolation/invalidation).
4. **R3 — Add Arcade lightgun & variable-field host plumbing.**
   - Add `LIGHTGUN` device (`ARCADE_GUN1`/`ARCADE_GUN2`) using `ControlKind::Pointer { role: PointerRole::Aim }` in `top-session/src/arcade/devices.rs` and `top-runtime/src/family/arcade.rs`.
   - Route `HostEventKind::Gun` and expose `GunGeometry` in `top-session/src/arcade/mod.rs`, forwarding to `ArcadeExt::arcade_set_cojag_guns`.
   - Add `BoardId::Cojag` variable-field deadline hook (shared prerequisite with Atomiswave/NAOMI) so TOM's programmable `HP`/`VP`/`VMODE` drives frame completion cleanly without hardcoding a fixed refresh ratio.

## 3. Arcade integration

### 3.1. ROM sets, CHD disks and firmware

- Add `crates/top-arcade/src/romset/cojag.rs` containing hash-verified recipes for all 13 CoJag sets (and 6 `freezeat` clones) from [Study §7](README.md#7-software-catalogue-summary).
- **ROM regions:**
  - `RegionId::MainCpu`: 2 MiB (`4× 512 KiB`, or 1 MiB `4× 256 KiB` on `freezeat*`) loaded with `LoadOp::Byte32(0..3)` (big-endian byte order: `3H/3P/3M/3K` on 68EC020, `HH/HL/LH/LL` on R3041).
  - `RegionId::Other(0)` (`waverom`): 4 KiB Jerry internal wave ROM (`jagwave.rom`, `LoadOp::Raw`, big-endian 16-bit words). Keep `jagwave.rom` as a shared auxiliary device set (`cojag_wave` or existing `jaguar` firmware lookup) so split sets work in place.
  - `RegionId::Graphics` (`romboard`, `cojagr3k_rom` only): 16 MiB loaded via 8-way 64-bit byte interleaving (`LoadOp::Group { width: 1, skip: 7 }` at offsets `0..7` for low 8 MiB and `0x800000..0x800007` for high 8 MiB; `fishfren` reloads its 4 MiB high bank at `0xC00000` to represent the unpopulated half mirror).
  - `RegionId::NvramDefault`: optional 2 KiB factory EEPROM (`28c16.17z` in `maxf_ng`).
- **Disk declarations:** Use `ChdEntry { region: RegionId::Disk, kind: ChdKind::HardDisk, writable: true, ... }` with the five verified CHD SHA-1s (`area51`, `area51t`, `maxforce`, `area51mx`, `vcircle`). Note that in MAME, `area51t`/`area51ta`/`area51a` (68EC020) are clones of `area51` (R3041), and `a51mxr3k`/`a51mxr3ka` (R3041) are clones of `area51mx` (68EC020): use `archive_parent` (not `parent`) across CPU-board boundaries because their program ROMs and CPU architecture differ completely!
- **Inventory-only refusal:** Follow `cps2::inventory_only` (`top-runtime/src/family/arcade.rs:124`) to audit and refuse protection-bearing sets (`maxforce`, `maxf_102`, `maxf_ng`, `area51mx`, `a51mxr3k`, `a51mxr3ka`) with a typed error until `U-6140` is solved honestly.

### 3.2. Cabinet controls and persistent media

- **Inputs:**
  - Lightgun cabinets (`area51*`, `maxforce*`, `area51mx*`): two `LIGHTGUN` ports (`PointerInput { x, y, offscreen, buttons }` + Start1/Start2 on `GPIO5`) plus `ARCADE_CABINET` (Coins 1–4, Self-Test, Volume Up, Volume Down on `GPIO3`).
  - Joystick cabinets (`vcircle`, `fishfren`, `freezeat*`): two JAMMA `JOYSTICK` ports (8-way + 3 buttons or 6 buttons for `vcircle` + Start1/Start2 on `GPIO5`) plus `ARCADE_CABINET` on `GPIO3`.
- **Persistent media (ADR-0070):**
  1. **`AT28C16` EEPROM (2,048 bytes, `erased: 0xFF`):** Stored per cabinet/set (`saves/arcade/<set>.eep`), initialized from `RegionId::NvramDefault` when present or `0xFF` otherwise.
  2. **HDD `.dif` overlay (sparse dirty 512-byte sectors):** Bound to base CHD SHA-1, stored under `saves/arcade/<set>.dif`, never mutating the read-only `.chd`. Savestates embed the dirty-sector map (or reference immutable base + dirty sectors) so rewind and reload stay 100% deterministic.

## 4. Scheduling, presentation and state

**Rational grid.** On `DomainId::Arcade` (`top-time/src/arcade.rs`), declare `ClockRatio::new(81_900_000_000, 1)`. Every CoJag clock divides into an exact integer tick period with zero drift:

| Clock domain | Nominal frequency | Period in `81.9 GHz` ticks | Notes |
|---|---:|---:|---|
| TOM / JERRY system (`PCLK`) | 26,000,000 Hz (`52 MHz / 2`) | **3,150** | GPU, DSP, OP bus, Blitter, TOM PIT, Jerry JPIT1–4, I²S `SCLK` |
| MC68EC020 host (`A053448`) | 25,000,000 Hz (`50 MHz / 2`) | **3,276** | Active on 68EC020 boards only |
| IDT 79R3041 host (`A055451`) | 20,000,000 Hz (`40 MHz / 2`) | **4,095** | Active on R3041 boards only (`U-6130`) |
| Video (`VCLK`, 4× NTSC `f_sc`) | `315,000,000 / 22` Hz (`14.318181... MHz`) | **5,720** | Half-rate `7.159090... MHz` = **11,440** ticks (`U-6130`) |
| Host PCM audio | 48,000 Hz | **1,706,250** | `StereoBox` projection from Jerry I²S frames |

Maximum `u64` span at `81.9 GHz` is `225,234,970 s` (~7.14 years). Reject any target beyond the representable horizon without mutating live state.

**Tie-breaking order.** Preserve Arcade's exclusive cut `[from, target)`. At a coincident edge settle:
1. Video `VCLK` sample (`top_tom::raster::Raster::tick` → OP bank swap, `VI`, lightgun beam-hit check against aimed `(x, y)` latching `Actel A1010B` HV counters and `IN3` valid flags).
2. System `PCLK` autonomous timers & I²S (`Raster::tick_pit`, `top_jerry::Jerry::sample` → `JPIT1–4`, I²S `StereoBox` hold, `VT83C461` ATA command/sector completion & `EINT0` edge, `AT28C16` write-cycle timer, `DS1232` watchdog).
3. Shared 64-bit bus arbitration (ending transfer commit → rank selection across Refresh, DSP DMA, GPU DMA, Blitter `BUSHI`, OP, DSP, boosted Host CPU, GPU, Blitter, normal Host CPU).
4. Coprocessor ticks (GPU, DSP, OP pixel step, Blitter inner step).
5. Host CPU tick (`top_m68020::Cpu::run_with_ipl` or `top_r3000::R3041::step`), sampling settled TOM `INT1` → IPL6 / IRQ4.
6. Audio 48 kHz `StereoBox::close` (applying `TEA6320T` mute/attenuation state).

**Presentation.** Drive Arcade frame emission from TOM's `Raster` field completion counter rather than `DriverInfo::frames_at` fixed cadence. Convert `JagSample` CRY16/RGB16/RGB24/VARMOD scanout to `0xAARRGGBB` for `Sink::frame_with_width`, publishing actual active aperture to `GunGeometry` so pointer coordinates map accurately into TOM's raster coordinates without MAME's hardcoded crosshair fudge factors.

**Savestate layout and identity.** Assign unique four-byte tags under `ARCD` (`schemas/arcade.lock`, shared chip layouts in `schemas/shared.lock`, witnesses in `crates/top-systems/tests/standalone_ids/arcade.rs`):

| Proposed path (trailing zeros omitted) | Contents |
|---|---|
| `0` | Existing `ARCD` machine, `ARC0` board ID (`Cojag`), tick and DIP header |
| `1` | CoJag board scalars (`ACJ0`): variant, schedule epoch, `misc_control`, `latch`, `DS1232` watchdog, `AT28C16` busy/enable, shared DRAM (4/6/8 MiB), private SRAM |
| `2` | Host CPU state: `MC68EC020` (`top-m68020`) **or** `IDT 79R3041` (`top-r3000` R3041 state + 2 KiB I-cache + 512 B D-cache) |
| `3` | TOM (`JTOM`-equivalent raster/CLUT/line buffers/INT1, OP, Blitter) and 64-bit bus arbiter |
| `3.1` | TOM GPU (`top-jrisc` `Variant::Gpu` + 4 KiB SRAM) |
| `4` and `4.1` | JERRY (`top-jerry` peripherals + `StereoBox` + `TEA6320T` I²C fader state) and DSP (`top-jrisc` `Variant::Dsp` + 8 KiB SRAM) |
| `5` | Storage: `VT83C461` + ATA drive state + dirty-sector `.dif` map (HDD boards) **or** ROM-board bank latches (ROM boards) |
| `6` | Actel `A1010B` lightgun HV latches, data-valid flags, current pointer/trigger/cabinet switch state |

Bind board variant, CPU continuation revisions (host + GPU + DSP), epoch, clock grid, resource table, assembled ROM digest, and base CHD SHA-1 (for HDD sets) into `Parameters` fingerprint. Live EEPROM bytes and `.dif` dirty sectors are mutable state, never fingerprint inputs.

## 5. Milestones and acceptance

~~~text
R0 (freeze witnesses)
 ├──> R1 (top-ata + HDD CHD/.dif) ──┐
 ├──> R2 (top-r3000 R3041 BE) ──────┼──> M0 (synthetic TOM/JERRY CoJag harness)
 └──> R3 (Arcade gun + var-field) ──┘      │
                                           ├──> M1 (68EC020 bring-up: area51a/t boot + self-test)
                                           ├──> M2 (R3041 ROM-board bring-up: fishfren, freezeat)
                                           ├──> M3 (R3041 HDD bring-up: area51, vcircle)
                                           ├──> M4 (Lightgun optical timing + TEA6320T audio)
                                           ├──> M5 (Resolve U-6140: maxforce, area51mx, a51mxr3k)
                                           └──> M6 (A/V determinism, savestates, profile qualification)
~~~

| Done | Stage | Work and exit criteria |
|---|---|---|
| [ ] | R0 | Retail Jaguar, CD32 (`top-m68020`), and PlayStation (`top-r3000`) witnesses frozen; zero schema drift. |
| [ ] | R1 | `top-ata` passes synthetic ATA-1/2 + `VT83C461` 32-bit PIO tests; `top-content` streams HDD CHD v5 (`GDDD`/`GDID`) read-only with deterministic `.dif` overlay persistence. |
| [ ] | R2 | `top-r3000` R3041 big-endian passes synthetic MIPS-I vector suite (unaligned `LWL`/`LWR`/`SWL`/`SWR`, `kuseg` `+0x4000_0000`, 2 KiB I-cache / 512 B D-cache, `IP2..IP7`, R3041 COP0 `Count`/`Compare`). |
| [ ] | R3 | `ArcadeSession` routes `HostEventKind::Gun` + `GunGeometry` and supports driver-owned variable field completion. |
| [ ] | M0 | Project-authored 68EC020 and R3041 test ROMs run on `top-arcade-cojag`, verifying 4–6 MiB DRAM, 32-bit GPU/DSP mailbox handoff, decoupled 26 MHz/14.318 MHz TOM raster+PIT, Jerry I²S PCM, `AT28C16` byte-lane writes, and `VT83C461` → `EINT0` → GPU IRQ1 transfer without external media. |
| [ ] | M1 | `area51a` / `area51t` (68EC020 + HDD) pass GUTS POST, RAM/ROM/HDD self-test, EEPROM save/reload across cold boot, and enter attract mode with audio and video. |
| [ ] | M2 | `fishfren` and `freezeat` (R3041 + 16 MiB ROM board) boot from `BFC00000`, switch GFX/SND banks cleanly, run self-test, and play with JAMMA inputs (validates R3041 independently of IDE). |
| [ ] | M3 | `area51` (R3041 + HDD) and `vcircle` (R3041 + HDD + `mainram2` + 6-button JAMMA) boot, stream HDD assets via GPU PIO, and reach playable intervals. |
| [ ] | M4 | Dual lightguns aim, shoot, calibrate in GUTS gun test, and reload offscreen on `area51` / `area51t` via beam-latched `GPIO2`; `VOLUMEUP`/`VOLUMEDOWN` drive `TEA6320T` attenuation cleanly. |
| [ ] | M5 | Settle `U-6140` hardware protection cleanly so `maxforce`, `maxf_102`, `maxf_ng`, `area51mx`, `a51mxr3k`, and `a51mxr3ka` pass genuine security checks with zero ROM patching. |
| [ ] | M6 | Determinism, save/restore mid-IDE-transfer & mid-gun-frame, `.dif` rewind, standalone IDs, `top-host-api/src/debug/family/arcade.rs` inspection, and Exact-vs-Fast profile qualification. |

## 6. Verification and execution profiles

- **CI without external media:** Project-authored synthetic 68EC020 and R3041 ROMs plus a tiny synthetic in-memory CHD/ATA disk image exercise: 32-bit GPU/DSP access, decoupled `PCLK`/`VCLK` edges, `VT83C461` 32-bit PIO + `EINT0` → GPU IRQ1, `.dif` write/readback/rewind, `AT28C16` D31..D24 vs D7..D0 lanes, `GPIO2` beam-time hit vs offscreen miss, `TEA6320T` I²C framing, and savestate round-trips one tick before, on, and after interrupts and sector completions.
- **Owner media runs:** Record set name, ROM/CHD hashes, board variant, cabinet inputs, seed, cut boundaries, and first divergence. Report skipped media tests explicitly; never commit ROMs, CHDs, or captures containing copyrighted media.
- **Debugger & i18n:** Expose side-effect-free CoJag inspection (host CPU state, TOM/JERRY/GPU/DSP regs, `VT83C461` ATA status/LBA, `GPIO2` gun latches, `TEA6320T` attenuation) in `crates/top-host-api/src/debug/family/arcade.rs` (never on common `Probe`), and place Arcade UI strings in `locales/<lang>/arcade.ftl`.
- **Execution profiles (ADR-0076 & [FAST-PATHS](../../process/FAST-PATHS.md)):** Ship **Exact** first with zero MAME spin-detection hooks and zero ROM patches. Because CoJag runs three processors (20–25 MHz 32-bit host + 26 MHz GPU + 26 MHz DSP), measure Exact frame time honestly before proposing any **Play** or **Fast** optimizations. Candidate derived fast paths—each guarded, toggleable, and verified against Exact—are: (1) JRISC decoded-instruction caching (reusing `top_jrisc::PlayCache` from `top-core/src/jag`); (2) guarded quiet-tick skipping when GPU/DSP are idle (`GO == 0`) or polling an unchanged mailbox with no bus/IRQ/timer edge pending (never keyed by title or hardcoded PC); and (3) bounded cooperative turn quanta disclosed under **Fast** until proven cycle-equivalent for **Play**.
