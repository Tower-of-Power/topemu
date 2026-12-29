<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega System E implementation plan and crate reuse audit

- 2026-12-29 · Arcade driver proposal `systeme` · [hardware study](README.md)
- Unknown range: [U-6210..U-6229](../../unknowns/RANGES.md) (`arcade`)
- Audited against [`main` at `2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d). Paths and line numbers refer to that revision.
- This plan allocates no numeric `BoardId`, savestate four-byte tag, or Cargo dependency yet. All System E execution and performance claims remain **unverified**.

**Shortest route.** Create a new kernel-free family crate `top-arcade-systeme` (mirroring `top-arcade-frogger`) that directly composes the existing **chip** crates — `top-z80`, **2× `top-vdp` (`Revision::Sms1`)**, and **2× `top-psg` (`Variant::SegaVdp`)** — without depending on `top-sms`. Land three minimal, backwards-compatible extensions to `top-vdp` (rich per-dot layer/transparency readout, swappable 16 KiB VRAM banks or dual-bank backing, and caller-supplied savestate instance tag), wire plain-Z80 sets first (*Hang-On Jr.* / *Transformer* / *Slap Shooter* / *Megumi Rescue*), then add an external bus-layer MC-8123 decryptor (leaving `top-z80`'s source tree untouched so its behaviour digest stays frozen) and the µPD4701AC / analogue input devices.

---

## 1. Architecture decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | Register under `Family::Arcade` / `System::Arcade` as `BoardId::SystemE` (next free variant after `Model1 = 7`), key `systeme`. | [ADR-0075 §§1–3](../../adr/0075-arcade-family.md) owns library detection, `arcade_set`, time domain, savestate header, and identity. |
| D2 | Create `crates/top-arcade-systeme` (`layer = "family"`) depending directly on chip crates (`top-z80`, `top-vdp`, `top-psg`, `top-bus`, `top-state`, `top-time`). Do **not** depend on `top-sms`. | Mirrors `crates/top-arcade-frogger/Cargo.toml:1–22`. Avoids family-to-family edges and leaves retail SMS/GG/SG-1000 decoding untouched. |
| D3 | Implement **MC-8123** decryption externally on the board's Z80 bus read/fetch handler (`CycleKind::Fetch` vs `CycleKind::Read`), never inside `top-z80`. | `top-z80` seals its entire source tree into its behaviour digest (`crates/top-core/src/cpu_identity.rs:6–10`). Keeping decryption on the bus keeps plain Z80 and all existing MD/SMS/Frogger/System32 witnesses frozen. |
| D4 | Keep `top-psg` unmodified where possible by driving two `Psg` instances via `Psg::clock_input()` (`lib.rs:968`) on the System E divider. | Avoids touching MD's `MASTER_TICKS_PER_INPUT = 45` (`lib.rs:193`). Audit `Psg::validate` before state restore (see §2.1). |
| D5 | Make minimal additive extensions to `top-vdp` (`layer = "chip"`) for dual-VDP compositing, 32 KiB banked VRAM, and per-instance savestate tags — zero behaviour change for retail SMS/GG/MD. | Reuses the existing, tested `Revision::Sms1` (`315-5124`) implementation instead of duplicating a Mode 4 renderer. |
| D6 | Use `ClockRatio::new(10_738_635, 1)` on `DomainId::Arcade = 28` (exact master crystal ticks) with a rational accumulator for 48 kHz audio (`715_909 / 3_200`). | Matches `top-arcade-frogger`; keeps Z80 T (`2`), VDP dot (`2`), and PSG input (`3`) exact integers with ~54,468 years of `u64` headroom. |
| D7 | Exact-first execution under [VISION](../../VISION.md), [FAST-PATHS](../../process/FAST-PATHS.md), and [ADR-0076](../../adr/0076-execution-profiles-and-downgrade.md). | No title-keyed hacks, no fabricated bank/IRQ timing, and no committed keys/ROMs. |

---

## 2. TopEmu crate reuse audit

Audited directly against `2e19e69f4257be9a15838d8b08dcaac3ed11185d`.

### 2.1 Chip and family crates

| Crate & layer | Audited paths | Reuse verdict | Gaps / required changes for System E |
|---|---|---|---|
| **`top-z80`** (`chip`, `#![no_std]`) | `Cargo.toml:1–21`, `lib.rs:1–60`, `state.rs:1–120`, `top-core/src/cpu_identity.rs:6–45` | **Direct reuse** (no code edits) | Already domain/period-parameterized via `Z80Config { master, domain: DomainId::Arcade, period: 2, silicon, private_ram_halt: false }`. Already reused by `top-arcade-frogger` and `top-arcade-system32` (`top-machine-arcade/src/state.rs:94–95`). Keep MC-8123 decryption on the bus adapter outside `top-z80` so its source-sealed digest stays unchanged. |
| **`top-vdp`** (`chip`, `#![no_std]`, `315-5124`) | `Cargo.toml:1–23`, `src/sms/mod.rs:28–31, 270–665`, `src/sms/ports.rs:1–184`, `src/sms/raster.rs:146–450`, `src/sms/render.rs:28, 580–680, 800–1020` | **Reuse with small additive extensions** | Already implements **`Revision::Sms1` (`315-5124`)**: 192-line cap, R2.D0 fold, R3/R4 plane masks, R5.D0 / R6.D1–0 gates, R1.D0 partial zoom (U-0410), line IRQ window `0..=191` (U-0401), and `Vdp::with_block_path(config, path)` (`mod.rs:413–423`). **Five concrete gaps to address:** (1) `DOT_TICKS = 30` (`raster.rs:146`) is hardcoded to MD's `161,079,525 Hz` grid — drive both VDPs via dot-level stepping (`advance_dot_with_video`) under a board-local divider or parameterize tick scale without altering SMS state bytes; (2) `Vdp` owns a single `0x4000`-byte `MemBlock` (`mod.rs:419`) — add a 2-bank 16 KiB swap handle (zero-copy) for System E's 32 KiB per VDP; (3) `mode4_signal` (`render.rs:943–956`) returns only `VideoSignal::Active(rgb222)` / `Border(rgb222)`, **stripping palette index, transparency, layer kind, R1.D6 display-enable, and R0.D5 mask** — add a side-effect-free rich dot query (e.g. `Mode4Dot`) for the Front/Back mixer; (4) `Scalars::visit_file` (`mod.rs:552–553`) hardcodes instance tag `*b"SVDP"` — expose a tag-parameterized `visit_file_as(visitor, tag)` for two instances (`*b"SEVF"`, `*b"SEVB"`); (5) `R0.D0` external sync is unmodelled ([U-6215](../../unknowns/U-6215-systeme-vdp-sync-lockstep.md)). |
| **`top-psg`** (`chip`, `#![no_std]`) | `Cargo.toml:1–22`, `src/lib.rs:193–290, 965–990, 1150–1185` | **Direct reuse** | `Variant::SegaVdp` (`lib.rs:254–262`) matches the 315-5124 integrated PSG (period 0 → 1, 16-stage LFSR, `SEGA_LEVELS_MILLI`). `advance_master_ticks` (`lib.rs:1160`) hardcodes MD's `MASTER_TICKS_PER_INPUT = 45` (`lib.rs:193`), **but `Psg::clock_input(&mut self)` (`lib.rs:968`) is already public and grid-independent**. Instantiate two `Psg`s, step both every 3 master crystal ticks (`10,738,635 / 3 = 3,579,545 Hz`), and mix `channel_levels_milli()`! Verify `Psg::validate` accepts `reached == 0 && master_phase == 0` with nonzero chip state across save/restore. |
| **`top-sms`** (`family`) | `Cargo.toml:1–28`, `src/board.rs:28–101, 251–484`, `src/decode.rs:103–324`, `src/audio.rs:62–200`, `src/output.rs:16–103` | **Do NOT depend on; reference constants only** | Encodes single-VDP retail console assumptions throughout: `DomainId::Md` + `period = 45` (`board.rs:28–34`), `Target::decode` (`decode.rs:103–196` — single VDP, cartridge slot 0–2, `$3E`/`$3F`, SMS1 open-bus), `Audio` (`audio.rs:62–97` — single PSG + optional YM2413), `SmsOutput` (`output.rs:16–90` — single uncomposited `VideoSample` stream). Copy no code; consult only `cycle_timing` (`decode.rs:268–296`) and `VideoBoot`/`PsgBoot` presets (`board.rs:412–466`) as reference facts. |
| **`top-arcade`** (`family`, kernel-free) | `Cargo.toml:1–20`, `src/driver.rs:9–154`, `src/cabinet.rs:1–128`, `src/nvram.rs:1–18`, `src/romset.rs:1–160`, `src/video.rs:1–32` | **Reuse + extend** | Add `BoardId::SystemE` (next free variant after `Model1 = 7`), `key() => "systeme"`. Add `crates/top-arcade/src/romset/systeme.rs` following `cps1.rs` / `cps2.rs` / `cps3.rs` / `system32.rs`. `DipBank` (`cabinet.rs:78–127`) handles 2× 8-bit banks natively; `ScreenSpec` (`video.rs:25–32`) handles `256×192`, `Rot0`/`Rot90`/`Rot270`, and exact `ClockRatio`. `CabinetInput` (`cabinet.rs:43–58`) is digital-only — extend the typed panel input pattern (`DrivingInputs`) for *Hang-On Jr.* steering/brake and *Riddle of Pythagoras*/*Megumi Rescue* optical dial. |
| **`top-machine-arcade`** (`machine`) | `Cargo.toml:1–28`, `src/drivers/mod.rs:1–248`, `src/run.rs:1–200`, `src/state.rs:1–200` | **Reuse + extend** | Add `top-arcade-systeme` dependency, `src/drivers/systeme.rs`, `ArcadeMachine::SystemE(Box<systeme::Cabinet>)` arm, `REGISTRY` game entries, `DriverConfig::SystemE`, `banks[..2]` DIP identity (`state.rs:133–151`), `z80_continuations()` (`state.rs:94–95`), and `from_game_with_eeprom` dispatch (`run.rs:73–135`). |
| **`top-session/src/arcade`** | `mod.rs:166–260, 309–380`, `devices.rs:1–120` | **Reuse + extend** | Add aspect-ratio arm in `mod.rs:166–170` (4:3 horizontal, 3:4 vertical), wire `WHEEL` (`id: 5`) for *Hang-On Jr.* steering/brake, and add a new rotary/dial `PortDevice` descriptor in `devices.rs` for µPD4701AC titles (*Riddle of Pythagoras*, *Megumi Rescue*). `ArcadeSession` currently uses `ExecutionReport::EXACT` (`mod.rs:329–331`). |
| **`top-runtime/src/family/arcade.rs`** | `arcade.rs:1–160` | **Reuse + minor check** | Whole-set resolver, archive lookup, `NATIVE_PORTS`, and save declarations already work. Stock System E has no battery NVRAM identified (re-verify per set before declaring `SAVES`). |
| **`top-systems` / `standalone_ids`** | `tests/standalone_ids/arcade.rs:1–120` | **Extend on implementation** | Append `SystemE` identity, blank-region boot, DIP-bank, MC-8123 bus-adapter, and savestate round-trip witnesses without touching existing `TestBoard`/`CPS1`/`CPS2`/`CPS3`/`Frogger`/`System32`/`Model1` assertions. |

### 2.2 Dependency graph (proposed)

```text
top-runtime, top-session, top-content -> top-systems (facade)
top-systems -> top-machine-arcade
top-machine-arcade -> top-core, top-arcade, top-arcade-systeme, top-state, top-time
top-arcade-systeme (family) -> top-bus, top-psg, top-state, top-time, top-vdp, top-z80
```

Zero family-to-family edges (`top-arcade-systeme` does **not** depend on `top-sms` or `top-arcade`), zero chip-to-chip edges, zero modifications to `top-z80`, and `#![no_std]` + `#![forbid(unsafe_code)]` + `#![deny(clippy::float_arithmetic)]` matching `top-arcade-frogger`.

---

## 3. Prerequisites and hardware verification gate (Stage 0)

Before writing `crates/top-arcade-systeme`, resolve the blocking unknowns from a pinned `mamedev/mame` revision (`src/mame/sega/segae.cpp`) and PCB documentation under [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md):

1. Pin the exact `segae.cpp` commit hash and record the exact Z80 I/O port map, ROM/VRAM bankswitching bitfields, reset latch values, dual-PSG routing, and Front/Back VDP select logic ([U-6211](../../unknowns/U-6211-systeme-banking-port-map.md), [U-6218](../../unknowns/U-6218-systeme-psg-port-routing.md)).
2. Verify exact `XTAL` frequency, Z80 wait states, and PSG divider across all PCB revisions ([U-6210](../../unknowns/U-6210-systeme-clocks-and-wait-states.md)).
3. Verify Front/Back VDP transparency mux signal, sync lockstep, and `/INT` wiring ([U-6214](../../unknowns/U-6214-systeme-vdp-transparency-mix.md)–[U-6216](../../unknowns/U-6216-systeme-vdp-irq-wiring.md)).
4. Audit the exact parent/clone tree, ROM sizes, CRC32/SHA-1 facts (without driver expression), `317-xxxx` key IDs, and encryption status of all nine target sets — especially *Tetris* (`tetrisse`), *Astro Flash* (`astrofl`) vs *Transformer* (`transfrm`), and *Riddle of Pythagoras* (`ridleofp`) ([U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md)).
5. Confirm control kits (*Hang-On Jr.* analogue ADC, *Riddle of Pythagoras* / *Megumi Rescue* µPD4701AC dial, *Slap Shooter* controls), screen orientations, and DIP switch banks per set ([U-6223](../../unknowns/U-6223-systeme-harness-io-map.md)–[U-6226](../../unknowns/U-6226-systeme-per-set-controls-dips.md)).

---

## 4. Time grid, scheduling, and savestate identity

### 4.1 Time grid

- **Recommended grid:** `ClockRatio::new(10_738_635, 1)` on `DomainId::Arcade = 28`:
  - `1` master crystal tick = `93.12 ns`
  - Z80 `T-state` = `2` ticks (`5,369,317.5 Hz`)
  - VDP dot (both chips) = `2` ticks (`5,369,317.5 Hz`)
  - PSG input clock (both chips, ÷3) = `3` ticks (`3,579,545 Hz`)
  - Full NTSC 192-line field (`342 × 262` dots) = `179,208` ticks (`59.922743 Hz`)
  - 48 kHz audio output accumulator: `10_738_635 / 48_000 = 715_909 / 3_200` ticks per stereo frame (zero drift, integer remainder carried in state)
- **Alternative exact LCM grid:** `ClockRatio::new(34_363_632_000, 1)` (`XTAL = 3,200`, `Z80 = 6,400`, `dot = 6,400`, `PSG = 9,600`, `48 kHz = 715,909` ticks) — yields ~17 years in `u64` if unified integer audio ticks are ever preferred over the rational accumulator.

### 4.2 Per-tick tie order (proposed)

At each exclusive target cut:
1. Advance both 315-5124 VDPs on the same dot ordinal (dot `d` for Front and Back together), capturing each chip's rich dot sample (`Mode4Dot`) and compositing Front over Back using the resolved transparency rule ([U-6214](../../unknowns/U-6214-systeme-vdp-transparency-mix.md)).
2. Update Z80 `/INT` from the resolved dual-VDP IRQ gate ([U-6216](../../unknowns/U-6216-systeme-vdp-irq-wiring.md)).
3. Advance both `top-psg` instances via `clock_input()` when the ÷3 phase wraps, mixing both chips' `channel_levels_milli()` into the 48 kHz accumulator.
4. Execute due Z80 M-cycles (`top-z80`), routing `CycleKind::Fetch` / `CycleKind::Read` through the optional MC-8123 bus decryptor and I/O cycles through the banking, VDP, PSG, and cabinet/peripheral decoders.

### 4.3 Savestate layout (append-only, ADR-0075 §2)

Unique four-byte tags to be allocated at implementation time and appended to `schemas/arcade.lock` (shared chip schemas remain in `schemas/shared.lock`):

| Path (trailing zeros omitted) | Proposed role | Notes |
|---|---|---|
| `[0]` | Existing `ARCD` / `ARC0` | Board ID, tick, primary DIP bank |
| `[1]` | System E board state | DIP bank 2, ROM/VRAM bank latches, audio accumulator remainder, frame/sync phase, IRQ/input latches, main 8 KiB WRAM, optional µPD4701AC / analogue ADC state |
| `[2]` | `top-z80` state | Existing `top-z80` layout + `z80_continuations()` digest in `Parameters` |
| `[3]` | Front 315-5124 VDP + 2× 16 KiB VRAM + 32 B CRAM | Distinct instance tag (e.g. `SEVF`) & `MemId.path` |
| `[4]` | Back 315-5124 VDP + 2× 16 KiB VRAM + 32 B CRAM | Distinct instance tag (e.g. `SEVB`) & `MemId.path` |
| `[5]` | Front `top-psg` state | Distinct instance tag (e.g. `SEPF`) |
| `[6]` | Back `top-psg` state | Distinct instance tag (e.g. `SEPB`) |

Fingerprint binds board ID, epoch, clock ratio, resource table, both DIP banks (`&self.banks[..2]`), `z80_continuations()`, region digest (including key-region digest for MC-8123 sets), cabinet control kit variant, and execution profile.

---

## 5. Milestones and acceptance criteria

```text
Stage 0 (pinned spec audit) -> M0 (top-vdp 3 extensions) -> M1 (top-arcade-systeme plain Z80)
  -> M2 (ROM/VRAM banking + dual-VDP mixer + dual-PSG audio)
  -> M3 (plain Z80 sets: hangonjr, transfrm, slapshtr, megumi)
  -> M4 (MC-8123 bus decryptor + key-region loading)
  -> M5 (MC-8123 sets: opaopa, fantzn2, tetrisse, astrofl, ridleofp)
  -> M6 (analog steering + uPD4701AC dial + full Arcade session / standalone_ids)
```

| Done | Stage | Exit criteria |
|---|---|---|
| [ ] | **Stage 0** | Pinned `segae.cpp` & PCB audit resolves `U-6210..U-6226` into a complete register/port contract; exact per-set catalogue verified (no keys/ROMs committed). |
| [ ] | **M0 (`top-vdp`)** | Additive extensions for (1) rich `Mode4Dot` readout (index, layer, R1.D6, R0.D5), (2) swappable 2× 16 KiB VRAM banks, and (3) instance-tag parameter on `visit_file`. All existing SMS/GG/MD tests stay green and byte-identical. |
| [ ] | **M1 (Skeleton)** | `crates/top-arcade-systeme` crate (`#![no_std]`, `#![forbid(unsafe_code)]`, `#![deny(clippy::float_arithmetic)]`) boots a **synthetic project-authored dual-VDP Z80 program** testing both VDPs, both PSGs, VRAM bank swaps, and `/INT`. Runs in CI with zero external media. |
| [ ] | **M2 (Dual A/V)** | Synthetic test verifies Front-over-Back transparency muxing (palette index 0, R7, R0.D5, R1.D6), independent CRAM (64 simultaneous colours), 342 T/line timing, 8-channel PSG mixing at 48 kHz, and deterministic savestate round-trip across mid-frame cuts. |
| [ ] | **M3 (Plain Z80)** | Plain Z80 sets declared in `top-arcade/src/romset/systeme.rs` and wired in `top-machine-arcade`. Verify `hangonjr`, `transfrm`, `slapshtr`, `megumi` boot, attract, coin, start, play, reset, and save/restore cleanly on owner media. |
| [ ] | **M4 (MC-8123 bus)** | External bus-level MC-8123 decryptor tested with a **synthetic 8 KiB key and synthetic encrypted Z80 program** (checking `/M1` opcode vs data fetch, address-bit indexing, reset, and zero modification to `top-z80`). Missing key returns typed error. |
| [ ] | **M5 (MC-8123 sets)** | Hash-verified external/user key regions bound per ADR-0075 §3 for confirmed MC-8123 sets (`fantzn2`, `opaopa`, plus whichever of `tetrisse`, `astrofl`, `ridleofp` Stage 0 confirms as encrypted). Full attract/coin/play/restore check on owner media. |
| [ ] | **M6 (Controls & UI)** | Analogue steering/brake panel (*Hang-On Jr.*), NEC µPD4701AC quadrature dial (*Riddle of Pythagoras*, *Megumi Rescue*), per-set orientation (`Rot0`/`Rot90`/`Rot270`), DIP bank UI strings in `locales/<lang>/arcade.ftl` (`tools/i18n/sync.py lock` & `lint`), passive debugger views in `top-host-api/src/debug/family/arcade.rs`, and `standalone_ids/arcade.rs` witnesses. |

---

## 6. Verification and execution profiles

- **Media-free CI tests:** Synthetic dual-VDP ROMs exercising Front/Back transparency, mid-frame VRAM bank swaps, dual-PSG tone/noise mixing, dual-VDP IRQ gating, MC-8123 synthetic-key fetch vs data reads, corrupted savestate rejection, and deterministic replay across arbitrary tick cuts.
- **Owner-media verification:** Record commit SHA, set hashes, DIP bytes, control kit, cut sequence, and first divergence (no ROMs, keys, or game-data captures in issues or PRs).
- **Exact first, fast paths later:** Ship **Exact** only initially (`ExecutionReport::EXACT`). System E's 5.37 MHz Z80 + dual 315-5124 + dual PSG workload is very light compared to 3D arcade systems, so only pursue proved line-batching fast paths (extending `top-vdp`'s existing `stable_mode4` fast path) if profiling shows a need, strictly following [FAST-PATHS.md](../../process/FAST-PATHS.md).
- **Lint note for docs/PRs:** Validate documentation and unknown metadata with `python3 tools/arch_lint.py` and `python3 tools/unknowns_index.py --check`. Never edit `docs/unknowns/INDEX.md`.
