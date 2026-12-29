<!-- SPDX-License-Identifier: MPL-2.0 -->
# American Laser Games 3DO arcade implementation plan

- 2026-12-29 · Arcade driver `alg3do` · [Hardware research](README.md)
- Unknown range: [U-6230..U-6249](../../unknowns/RANGES.md) · Audited against base commit `2e19e69f4`
- This plan allocates no `BoardId` numeric value, savestate chunk tag, or new crate dependency yet. All ALG 3DO arcade execution and performance claims remain **unverified**.

**Shortest route.** TopEmu already boots retail 3DO software, decodes `0x4D` light guns (passing the *Mad Dog McCree* gate in `gameplay_tests.rs`), and frames *Orbatak*'s `0xC0` pod and `0x49` trackballs. The shortest path to a clean, ADR-0075-compliant ALG 3DO arcade driver is: (1) extract the kernel-free Opera board composition out of `top-machine-tdo` so `top-machine-arcade` never depends on `top-machine-tdo`; (2) generalize the PBUS/gun/audio helpers away from retail-only `TdoTimebase` and `ROM_LEN = 1 MiB` assumptions; (3) add compressed CD-ROM CHD streaming to the arcade launch pipeline via the existing `top-content/src/disc/chd.rs` reader; and (4) register `alg3do` sets, lightgun/trackball cabinet controls, and cabinet-scoped 32 KiB SlowBus SRAM under `top-arcade`, `top-machine-arcade`, and `top-session/src/arcade`.

---

## 1. Decisions and ownership

| # | Decision | Basis |
|---|---|---|
| D1 | Register ALG 3DO arcade as a single board family in **Arcade** (`Family::Arcade`, `BoardId::Alg3do`, key `alg3do`), **not** as a new top-level system and **not** mixed with retail `TdoProfile`. | [ADR-0075 §1](../../adr/0075-arcade-family.md#1-registration-and-layers). Retail 3DO keeps `top-machine-tdo` and `TdoNvramProfiles` untouched. |
| D2 | **Zero machine-to-machine edge.** `top-machine-arcade` must NOT depend on `top-machine-tdo`. Extract shared Opera board wiring into a kernel-free family layer consumed by both machines. | [ADR-0075 §1](../../adr/0075-arcade-family.md#1-registration-and-layers), enforced by `tools/arch_lint.py`. |
| D3 | Use `DomainId::Arcade = 28` with an `ArcadeTimebase` carrying the NTSC 3DO rational grid (`264_600_000_000 Hz`, 25 MHz B-clock period `10_584` ticks, 12.5 MHz ARM60 period `21_168` ticks). | [ADR-0075 §2](../../adr/0075-arcade-family.md#2-time-and-state), `crates/top-time/src/arcade.rs:1-68`, `crates/top-time/src/lib.rs:1191-1226`. |
| D4 | **Exact first, no title hacks, no BIOS HLE.** Run real arcade firmware from reset; keep every fast path (including `tdo-play` 64-tick turns) out of initial launch until qualified against Exact under ADR-0076. | [VISION.md](../../VISION.md), [FAST-PATHS.md](../../process/FAST-PATHS.md), [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md). |
| D5 | **Konami M2 is excluded.** Do not add PowerPC 602 / M2 stubs to `top-tdo` or `alg3do`. | [Study §6](README.md#6-boundary-vs-konami-m2). |

---

## 2. TopEmu crate reuse audit

Audited at base commit `2e19e69f4`. Every chip crate already satisfies `layer = "chip"` with no kernel dependency.

| Crate / module | Current role & audited files | Reuse verdict | Required change / boundary |
|---|---|---|---|
| **`top-arm`** | `armv3` (`Arm60`, `Arm60Config`, `Arm60State`); `layer = "chip"` (`Cargo.toml:1-23`). | **Reuse as-is** | None. Both retail 3DO and ALG 3DO run the exact same ARM60 core. |
| **`top-madam`** | Memory controller, CEL engine, matrix math, VDL/SPORT/audio/PBUS DMA; `layer = "chip"` (`Cargo.toml:1-19`). | **Reuse as-is** | None for `Exact` timing. `CelTimingPolicy::Exact` default matches arcade baseline. |
| **`top-clio`** | Interrupts, timers, XBUS host registers, VDLP scanout, `ADBIO` ROM select; `layer = "chip"` (`Cargo.toml:1-19`). | **Reuse as-is** | None. Confirm whether Coyote uses `ADBIO` lines ([U-6232](../../unknowns/U-6232-alg3do-coyote-wiring.md)). |
| **`top-dspp`** | Embedded DSPP audio processor; `layer = "chip"` (`Cargo.toml:1-19`). | **Reuse as-is** | None. |
| **`top-tdo`** | `layer = "family"` (`Cargo.toml:1-30`): `audio.rs`, `config.rs`, `fmv.rs`, `open_rom.rs`, `pbus_chain.rs`, `pbus_chain/devices.rs`, `pbus_chain/gun.rs`. | **Reuse with small generalizations** | (1) `config.rs:18` fixes `ROM_LEN = 1_048_576` — support 512 KiB `saot_rom2.bin` mapping once [U-6231](../../unknowns/U-6231-alg3do-bios-rom-map.md) is settled, keeping retail `TdoProfile` strict. (2) `pbus_chain/gun.rs:58-76` and `audio.rs:1-60` accept `TdoTimebase` directly — parameterize over plain clock constants (or construct a matching `TdoTimebase`) so `alg3do` works on `DomainId::Arcade`. (3) `pbus_chain/devices.rs:43-50,224-230` already models `LightGun` (`0x4D`), `Mouse` (`0x49`), and `ArcadePod` (`0xC0`); add arcade holster/order configuration (P2-before-P1, [U-6236](../../unknowns/U-6236-alg3do-lightgun-order-protocol.md), [U-6237](../../unknowns/U-6237-alg3do-lightgun-holster-reload.md)). (4) `fmv.rs` and `open_rom.rs` are unused by ALG 3DO cabinets. |
| **`top-machine-tdo`** | `layer = "machine"` (`Cargo.toml:1-30`): `board.rs`, `bus.rs`, `drive.rs`, `drive_impl.rs`, `xbus.rs`, `pbus.rs`, `nvram.rs`, `machine.rs`, `machine/play.rs`, `state.rs`, `video.rs`, `debug.rs`. | **Cannot depend on directly — extract shared core** | `top-machine-arcade` must not import `top-machine-tdo`. Extract reusable Opera bus/board/XBUS/video/scheduler logic into a kernel-free family crate (or `top-tdo` submodules — keeping `top-core` out!). **Key blocker found:** `drive_impl.rs:14` imports `top_core::{CdMedia, CdTrack, Frame, MediaFault}` directly; decouple it behind a small sector-source trait or `top-disc` types so both machines supply media adapters. Keep `nvram.rs` (`TdoNvramProfiles` indexed by retail `TdoProfile`), `debug.rs` retail wrappers, and `machine/play.rs` (`tdo-play`, `U-1023`) local to `top-machine-tdo` until qualified for arcade. |
| **`top-arcade`** | `layer = "family"` (`Cargo.toml:1-20`): `driver.rs` (`BoardId`, `DriverInfo`, `DriverRegistry`), `cabinet.rs` (`CabinetInput`, `DipBank`), `nvram.rs` (`NvramDecl`, `NvramKind`), `romset.rs` (`ChdEntry`, `ChdKind::CdRom`), `romset/cps3.rs` (CD CHD precedent), `video.rs`. | **Reuse & extend** | (1) Append `BoardId::Alg3do` (key `"alg3do"`) in `driver.rs:9-31`. (2) Add `romset/alg3do.rs` declaring `alg3do` auxiliary BIOS set and `sht3do` / `orbatak` game recipes with `ChdKind::CdRom` once hashes are verified ([U-6242](../../unknowns/U-6242-alg3do-title-manifest.md)). (3) `cabinet.rs:7-55` holds digital buttons only — pair with typed lightgun (`aim`, `trigger`, `holster`, `buttons`) and dual-trackball (`dx`, `dy`) panel inputs in `top-machine-arcade`. |
| **`top-machine-arcade`** | `layer = "machine"` (`Cargo.toml:1-28`): `drivers/mod.rs` (`ArcadeMachine`, `REGISTRY`, `Sink`), `run.rs` (`Arcade`), `state.rs` (`Parameters`, `DriverConfig`). | **Extend** | Add `drivers/alg3do.rs` and `ArcadeMachine::Alg3do(Box<alg3do::Cabinet>)`. Extend `DriverConfig` and `state.rs:77-90` (`continuations`) with ARM60 continuation identity. Wrap the shared Opera board with ALG Coyote PBUS wiring, `DomainId::Arcade` timestamp mapping, and 32 KiB SlowBus SRAM attachment. **Note:** `DriverInfo::next_frame` (`driver.rs:64-78`) assumes fixed frame duration; 3DO VDL/CLIO field edges follow live raster timing — add a dynamic field-deadline hook (shared prerequisite with Atomiswave/NAOMI plans). |
| **`top-session/src/arcade`** | `mod.rs` (`ArcadeSession`, `cabinet_save`, `PORTS`, `advance`, `run_frame`), `devices.rs` (`ARCADE_P1..P4`, `DRIVING`, `ARCADE_CABINET`), `state.rs`. | **Extend** | (1) `devices.rs` has no lightgun or trackball `DeviceControls` descriptors — add `LIGHTGUN` and `TRACKBALL` controls and `PortDevice` IDs alongside `JOYSTICK`/`WHEEL`. (2) `mod.rs:49-59,141-161` selects one primary save (plus CPS-3/Model 1 special cases) — register 32 KiB cabinet-scoped `BatterySram` (`SaveDecl` matching ADR-0070, not fixed 256 B default in `top-runtime/src/family/arcade.rs:40-50`). (3) `mod.rs:440-456` computes `PcmBatch.first` from `cut.edge * RATE / clock` — preserve `TdoAudioState::output_index` directly across cuts and restore! (4) Check `aspect` match (`mod.rs:165-171`) for `4:3` CRT presentation. |
| **`top-content` & `top-disc`** | `top-content/src/arcade/mod.rs` (whole-set discovery & CHD SHA-1 check); `top-content/src/disc/chd.rs` (compressed CHD v5 CD-ROM reader); `top-disc/src/chd.rs` (uncompressed GD-ROM `CHGD` only). | **Reuse `top-content/src/disc/chd.rs`** | **Important gap:** `top-disc/src/chd.rs:1-30` rejects compressed CD-ROM CHDs (`cdlz`/`cdzl`/`cdfl`). Reuse `top-content/src/disc/chd.rs` on the host side to stream CD-ROM sectors into `MeiDrive`, verifying header SHA-1 against `ChdEntry`. Open CHDs strictly read-only. |
| **`top-runtime/src/family/arcade.rs`** | Arcade launch, `SAVES`, `PORTS`, multi-device precedent (`arcade/cps3.rs`). | **Extend** | Add `arcade/alg3do.rs` save descriptor (32 KiB `BatterySram`, cabinet-scoped) and attach the validated CD-ROM CHD sector stream. |
| **`top-host-api/src/debug/family/`** | `tdo.rs` exists; no `arcade.rs` yet. | **Coordinate** | Keep any ALG 3DO board inspection (PBUS packet log, Coyote switches, gun counter, NVRAM view) in a new `arcade.rs` family debugger extension, never on `Probe`. |

---

## 3. Target dependency graph

No machine-to-machine edge, no chip-to-chip edge, and zero `top-core` dependency in `family` or `chip` crates (`tools/arch_lint.py` compliant):

```text
top-runtime, top-session, top-content -> top-systems (assembly facade)
top-systems -> top-machine-tdo, top-machine-arcade

top-machine-tdo    -> top-core, top-tdo, top-arm, top-madam, top-clio, top-dspp
top-machine-arcade -> top-core, top-arcade, top-tdo, top-arm, top-madam, top-clio, top-dspp
                      (+ existing top-arcade-cps*, frogger, model1, system32)

top-tdo (family, kernel-free) -> top-madam, top-clio, top-audio, top-cl450,
                                 top-mpeg1-audio, top-bus, top-state, top-time
top-arcade (family, kernel-free) -> top-state, top-time
```

*Note:* If extracting `board.rs`/`bus.rs`/`drive_impl.rs`/`xbus.rs` makes `top-tdo` overly broad for `top-arm` or `top-dspp`, place the shared Opera board wiring in a focused kernel-free family crate (e.g. `top-tdo-board`) consumed by both `top-machine-tdo` and `top-machine-arcade`. Keep `top-tdo` and `top-arcade` independent of each other.

---

## 4. Time, savestate layout, and identity

- **Domain & clock:** `DomainId::Arcade = 28` at `264_600_000_000 Hz` (exact NTSC 3DO grid from `top-time/src/lib.rs:1191-1226`: `5_292` ticks per 50 MHz S-clock, `10_584` ticks per 25 MHz B-clock / DSPP, `21_168` ticks per 12.5 MHz ARM60 cycle).
- **Exclusive cuts & tie order:** Preserve ADR-0075 exclusive cuts. Settle events using the audited ADR-0026 Opera tie order (SPG/CLIO, PBUS, audio/DSPP, CEL, XBUS/CD, ARM60). Keep `tdo-play` (`64`-tick turns) off until independently qualified.
- **Proposed `ARCD` chunk paths** (append tags to `schemas/arcade.lock` at implementation; shared chips remain in `schemas/shared.lock`):

| Path (trailing zeros omitted) | Contents |
|---|---|
| `0` | Existing `ARCD` machine, `ARC0` header (`board_id`, tick, DIP bank) |
| `1` | ALG 3DO board state, reset shadow, `MSYSBits`, 2 MiB DRAM, 1 MiB VRAM, 32 KiB SlowBus SRAM |
| `2` | `Arm60` continuation (`ARM6` layout in `shared.lock`) |
| `3` | `Madam` (`MADA`) |
| `4` | `Clio` (`CLIO`) |
| `5` | `Dspp` (`DSPP`) |
| `6` and `6.1` | `XbusFabric` (`TXBS`) and `MeiDrive` (`TDRV` + 32 KiB ring buffer) |
| `7` | `TdoPbusState` (`TPBS`) + Coyote arcade input/gun/trackball latches |
| `8` | `TdoAudioState` (`TAUD` 147/160 resampler + `output_index`) |

- **Fingerprint inputs:** `MACHINE_TAG`, `BoardId::Alg3do`, driver epoch, clock ratio, resource table fingerprint, `Arm60` continuation identity, verified BIOS region digest, CHD canonical disc digest, cabinet control kit (`dual_gun` vs `orbatak_trackball`), and switch/DIP settings. Mutable 32 KiB SRAM is state, never part of the static fingerprint.
- **Identity tests:** Extend `crates/top-systems/tests/standalone_ids/arcade.rs` and preserve all existing `tdo` and `arcade` witnesses unchanged.

---

## 5. Milestones and acceptance criteria

| Done | Stage | Work & exit criterion |
|---|---|---|
| [ ] | **R0 — Freeze witnesses** | Capture existing `top-machine-tdo` retail witnesses (including `standalone_ids/tdo.rs` and `pbus_tests/devices.rs`) unchanged before any extraction. |
| [ ] | **R1 — Extract Opera board** | Move kernel-free Opera bus, XBUS, and decoupled `MeiDrive` sector-source trait out of `top-machine-tdo`. Verify zero `top-machine-tdo` dependency from `top-machine-arcade` and identical retail witnesses. |
| [ ] | **R2 — Generalize clock & ROM** | Parameterize `pbus_chain/gun.rs` and `audio.rs` over plain clock constants; add explicit 512 KiB ROM decode rule for `alg3do` ([U-6231](../../unknowns/U-6231-alg3do-bios-rom-map.md)) without loosening retail `ROM_LEN`. |
| [ ] | **M0 — Synthetic `alg3do` boot** | Register `BoardId::Alg3do` with a project-authored ARM60 diagnostic ROM & synthetic CD-ROM verifying reset shadow, `MSYSBits`, SlowBus SRAM read/write, CLIO timers, DSPP audio, and `TPBS` gun/trackball packets under `DomainId::Arcade`. Runs in CI with no external media. |
| [ ] | **M1 — Real BIOS & CHD launch** | Wire `top-content/src/disc/chd.rs` read-only CD-ROM CHD streaming and verified `alg3do` firmware into `top-runtime/src/family/arcade.rs`. Boot real `alg3do` firmware from reset to disc probe without HLE or RSA bypass hacks. |
| [ ] | **M2 — *Shootout at Old Tucson*** | Implement dual-gun Coyote PBUS mapping (confirm P2-before-P1 order, holster/offscreen reload, trigger, coin, service, start — [U-6236](../../unknowns/U-6236-alg3do-lightgun-order-protocol.md), [U-6237](../../unknowns/U-6237-alg3do-lightgun-holster-reload.md)). Verify coin-up, aiming, shooting, off-screen reload, operator menu, and 32 KiB SRAM persistence across cold boot. |
| [ ] | **M3 — *Orbatak*** | Implement `0xC0` arcade button pod + dual `0x49` trackballs ([U-6238](../../unknowns/U-6238-alg3do-orbatak-controls.md)). Verify axis polarity, coin/start/service, and SRAM persistence. |
| [ ] | **M4 — Additional verified kits** | Verify whether any ALG 3DO conversion-kit discs exist for *Mad Dog McCree*, *Crime Patrol*, *Drug Wars*, or *The Last Bounty Hunter* ([U-6242](../../unknowns/U-6242-alg3do-title-manifest.md)) and register only confirmed arcade sets. |
| [ ] | **M5 — A/V, state & profiles** | Verify 48 kHz `PcmBatch.first` continuity, CRT aspect ratio, save/reload/rewind determinism across mid-PBUS-shift cuts, and profile qualification if `tdo-play` is later offered (Exact remains default). |

---

## 6. Verification and hard constraints

- **CI without media:** Project-authored ARM60/DSPP fixtures exercise 512 KiB ROM mirroring, 32 KiB SlowBus SRAM byte-lane accesses, `0x4D` lightgun trigger/hit/offscreen/holster packets, P2-before-P1 ordering, `0xC0` + dual `0x49` *Orbatak* clamping and sign polarity, XBUS sector streaming, dynamic field cuts, and savestate round-trips one tick before/on/after PBUS `Load` and beam-hit edges.
- **Owner media verification:** Keep all BIOS dumps, CHDs, and game captures strictly out of commits, issues, and PRs. Record firmware SHA-1, CHD header SHA-1, input edges, profile, and first divergence; mark skipped media tests explicitly.
- **Localization:** Any arcade-specific product strings (control labels, options) go in `locales/<lang>/arcade.ftl`, followed by `tools/i18n/sync.py lock` and `tools/i18n/sync.py lint`.
- **Fast paths & hacks:** No BIOS HLE, no forced gun hits, no RSA patching, and no title-keyed branches. Any future speed-up must document its guard and match Exact per [FAST-PATHS.md](../../process/FAST-PATHS.md). Any temporary workaround requires registration in [HACKS.md](../../process/HACKS.md).
