<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0029 — NES / Famicom family

- Status: Accepted as implemented, 2026-12-24, by the architecture guardian under the owner's delegation. See "Review at acceptance" below.
- Date: 2026-12-20
- Deciders: project owner or delegated orchestrator (review recorded at the end)
- Scope: **M-NES** epic (`#353`), covering the NES, Famicom, Dendy, and Famicom Disk System (`HVC-022`) family (`System<Nes>`), shared crate contracts, and implementation gates (`#531` onward). Nintendo Vs. System (`#315`) and PlayChoice-10 (`#316`) are deferred and refused with typed diagnostics.
- Basis: M-NES plan r2 (D1–D10, review blockers 1–11), [ADR-0002], [ADR-0003], [ADR-0004], [ADR-0005], [ADR-0006], [ADR-0011], [ADR-0013], [ADR-0015] (A-SG compatibility-exception policy), [ADR-0016] (single-domain `Timebase` and `t−1 / t / t+1` witness table), [ADR-0025], [ADR-0027], and [ADR-0028].
- Stage-1 behavioural specs (hardware authority for the Stage-2 implementation, written under the [clean-room policy]):
  - [6502 / Ricoh CPU spec] (`crates/top-6502/src/lib.rs`) and [frozen CPU bus contract] (`crates/top-6502/src/bus.rs`)
  - [PPU spec (`S-NES-PPU`, `#499`)] (`crates/top-ppu/src/lib.rs`)
  - [APU spec (`S-NES-APU`, `#504`)] (`crates/top-apu/src/lib.rs`)
  - [System & DMA spec (`S-NES-SYS`, `#508`)] (`crates/top-core/src/nes/mod.rs`)
  - [Cartridge & tier-1 boards spec (`S-NES-BOARD`, `#513`)] (`crates/top-cart/src/nes/mod.rs`)
- Unknowns ledger: 35 NES-relevant entries (`U-1100`–`U-1105`, `U-1110`–`U-1117`, `U-1130`–`U-1136`, `U-1140`–`U-1147`, `U-1400`–`U-1405`) in [docs/unknowns/INDEX.md][unknowns].

## Context

The Nintendo Entertainment System, Family Computer, and discrete PAL/Dendy variants pair a Ricoh 6502-derived SoC (`RP2A03`/`RP2A07`/`UA6527P`, integrating the decimal-disabled CPU, five-channel non-linear APU, controller I/O, and overlapping OAM/DMC DMA engines) with a cycle-coupled PPU (`RP2C02`/`RP2C07`/`UA6538`) driven from a single board crystal. Unlike systems with fixed scanline interrupts or in-ROM headers, NES accuracy depends on sub-CPU-cycle phasing between `M2`, PPU dots, `$2002` VBlank/NMI races, DMA-induced repeated I/O reads and `$4000–$401F` split-register decode, full CPU and PPU address-pin observation by cartridge ASICs (`MMC3` `A12` filtering, `MMC5` `$2000–$2002` snooping, `MMC2`/`MMC4` post-fetch tile latches), independent cartridge oscillators (`VRC7`), and external container/hash resolution across `iNES 1.0`, `NES 2.0`, `UNIF`, headerless dumps, and Famicom Disk System images.

The five merged Stage-1 `//!` specifications own all hardware facts, register maps, emulator comparisons (Mesen2 at `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` as reference authority across all five specs; ares at `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` as comparison across `S-NES-PPU`, `S-NES-APU`, `S-NES-SYS`, and `S-NES-BOARD`, while `top-6502` compares against Stella, Gopher2600, MAME, and the NMOS netlist), and confidence grades. This ADR translates those specifications and the 35 open unknowns into an implementable, deterministic TopEmu architecture without introducing ROMs, BIOS images, or external emulator code into the repository. Verification media are referenced exclusively by SHA-256 digest in [`corpus/testroms/nes.sha256`][nes-manifest].

---

## Decisions

### 1. `System<Nes>` composition, profiles, library entries, and FDS contract

#### 1.1 Static composition and crate ownership

Construct `System<Nes>` in `top_core::nes` using one static [`Composition`][Composition] with the Ricoh 6502 master at rank 0 and identical Fast and Exact intra-tick tie ordering (`tie_rev = 1`). All console, timing, silicon-revision, and board profiles are resolved immutably at load before constructing the machine.

| Crate / module | Ownership and boundary (`#![no_std]`, `#![forbid(unsafe_code)]`, `#![deny(clippy::float_arithmetic)]` across `CORE_LAYER`) |
| --- | --- |
| `top-6502` | Frozen NMOS Ricoh CPU profiles (`Rp2a03`, `Rp2a07`) and resumable `Proposal`/`Receipt` bus contract ([`crates/top-6502/src/bus.rs`][6502-bus]). Vector harness remains in `top-vectors`. |
| `top-ppu` | `RP2C02G`, `RP2C07`, and `UA6538` PPU raster, scroll/fetch pipeline, OAM/secondary OAM, I/O latch decay, `/NMI` line, and canonical dot stream (`CHIP_CRATES`). |
| `top-apu` | `RP2A03`/`RP2A07`/`UA6527P` Pulse 1/2, Triangle, Noise, DMC reader/output unit, frame counter, IRQ/DMA handoff, and digital integer stems (`CHIP_CRATES`). |
| `top-ym2413` / future `top-ay` | Shared FM/PSG chip crates (`CHIP_CRATES`) instantiated as **siblings in `top-core::nes`** for `VRC7` (OPLL variant) and `Sunsoft 5B` (YM2149F-derived PSG, with `top-ay` registered as a chip in its manifest). |
| `top-cart::nes` | Pure container parsers (`iNES 1.0`, `NES 2.0`, `UNIF`, hash-verified headerless, FDS/QD framing), staged timing/console/board resolver, and tier-1/2 board metadata (`CHIP_CRATES`). |
| `top-audio::nes` | Deterministic integer non-linear Ricoh DAC (`PULSE_LUT` + exact `u64` TND), expansion-audio mixing, Q16 DC-blocking HPF, and exact rational 48 kHz stereo resampling. |
| `top-core::nes` | `System<Nes>`, `Composition`, 2 KiB WRAM, open-bus latches, controller I/O, shared OAM/DMC DMA arbiter, closed-enum board dispatch (`NesBoard`), sibling expansion-audio units (`Vrc6`, `N163`, `Mmc5`, `FdsAudio`, `top-ym2413`, `top-ay`), FDS RAM adapter/drive (`C12`), and stoppable debug entry. |
| `top-content` | File/archive probing, FDS BIOS firmware slot (`Slot::FdsBios`), header-aware `IPS`/`BPS`/`UPS` soft patching (`#694`: never apply a headered patch to a headerless body or vice versa; patched bytes re-enter D6 Stage 1), and shared loader facade. |
| `top-session::nes` | `NesSession`, confirmed battery/FDS-delta persistence, cheats, what a movie's manifest asks (ADR-0042), ADR-0005 claims gate, presentation (palette, `.pal`, NTSC composite, RC EQ, crop, `8:7` PAR), and `NesSharedObserver`. |

Per [`tools/arch_lint.py`][arch-lint], `top-ppu`, `top-apu`, `top-6502`, `top-cart`, and `top-ym2413` belong to `CHIP_CRATES` and may depend only on `FOUNDATION` (`top-time`, `top-state`, `top-bus`, `top-cheats`), never on each other or on `top-core`.

#### 1.2 Console profiles (all 6 hardware profiles from `S-NES-SYS`)

Freeze the six retail/hardware console profiles in `NesConsoleProfile`:

| Profile | Discriminant | Baseline CPU / PPU | Dividers (CPU/PPU) | `M2` high / cycle | Reset resets PPU | Hardwired pads | Pad 2 mic | Expansion port | Expansion-audio loop | Emphasis R/G | Forced OAM refresh | DMA / `/OE` port clock | `$4016`/`$4017` open-bus mask |
| --- | ---: | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `Nes001` | `0` | `RP2A03G` / `RP2C02G` | `12 / 4` | `15 / 24` | Yes | No | No | 48-pin bottom | No (stock) | NTSC (R,G,B) | No | 2A03 / contiguous | `$E0` / `$E0` |
| `Nes101` | `1` | `RP2A03G` / `RP2C02G` | `12 / 4` | `15 / 24` | No | No | No | None | No | NTSC (R,G,B) | No | 2A03 / contiguous | `$E4` / `$E0` |
| `FamicomRf` (`HVC-001`) | `2` | `RP2A03G` / `RP2C02G` | `12 / 4` | `15 / 24` | No | Yes (pad 2 no Sel/Start) | Yes (`$4016.2` + audio) | DA-15 | Yes (pins 45/46, tap pre-loop) | NTSC (R,G,B) | No | 2A03 / M2 per-cycle | `$F8` / `$E0` |
| `AvFamicom` (`HVC-101`) | `3` | `RP2A03G` / `RP2C02G` | `12 / 4` | `15 / 24` | No | No (7-pin D0 only) | No (`$4016.2 = 0`) | DA-15 | Yes (pins 45/46, tap post-loop) | NTSC (R,G,B) | No | 2A03 / contiguous | `$F8` / `$E0` |
| `PalNes` | `4` | `RP2A07` / `RP2C07` | `16 / 5` | `19 / 32` | Yes | No | No | 48-pin bottom | No (stock) | Swapped (G,R,B) | Lines 265–310 | 2A07 `SYNC` / φ2 per-cycle | `$E0` / `$E0` |
| `Dendy` | `5` | `UA6527P ÷15` / `UA6538` | `15 / 5` | `U-1100` | Board (`U-1103`) | Board (`U-1103`) | Board (`U-1103`) | Board (`U-1103`) | Yes (timing-only default; board `U-1103`) | Swapped (G,R,B) | No | 2A03 ref (`U-1102`) / board | Board (`$E0/$E0` timing-only) |

- **Timing-only Dendy baseline:** When no named clone PCB wiring is supplied, `Dendy` uses detachable, no-mic, 2A03-reference I/O with expansion-audio mixing enabled (`S-NES-SYS` §7, `S-NES-APU` §9). Discrete `UA6527P` `÷16` lots (e.g., lot 8916S) are outside the default `÷15` Dendy profile (`U-1102`, `U-1103`).
- **Silicon sub-profiles (`NesApuRevision`):** Separate from board form factor, machine identity records `NtscRp2a03G` (default), `NtscRp2a03H` (enables 1-byte DMC duplication glitch, `U-1132`), `NtscRp2a03Rev0` (no Noise Mode 1, index `$F = 2,046` CPU cycles, `U-1135`), `PalRp2a07`, `DendyUa6527p`, and `DendySwappedDuty` (pulse duty bits `7 <-> 6` swapped, `U-1135`).
- **Modded NES expansion-audio isolation:** A hardware-modded `NES-001` with bottom expansion-port pin 3 bridged to cartridge `EXP6` is a distinct explicit board option (`nes001_exp_audio_mod: bool`, default `false`), recorded in machine identity and never enabled silently on stock `Nes001` or `Nes101`.

#### 1.3 Library entries (Plan D2)

Expose **two** library entries (`top_cart::Family` variants) backed by the same `System<Nes>` and `NesSession`:

1. **`Family::Nes`** — UI label **`"NES / Famicom"`** (`frame_cut() = 1`). Console form factor (`NES-001`, `NES-101`, `Famicom`, `AV Famicom`, `Dendy`) and timing/region (`NTSC`, `PAL`, `Dendy`) appear as metadata badges rather than separate library shelves.
2. **`Family::Fds`** — UI label **`"Famicom Disk System"`** (`frame_cut() = 1`). Groups `.fds` and `.qd` disk titles separately so BIOS prerequisites, multi-side disk controls, and sidecar delta management stay clear to the user.

#### 1.4 Famicom Disk System (`HVC-022`) contract (Plan D8, provisional pending `#853` `S-NES-FDS`, for `#855`)

*Provisional contract pending `#853` (`S-NES-FDS`):* hardware drive timing and register details will be finalized in `#853` before `#855` (`I-NES-FDS1`) implements them; the architectural boundaries below govern identity, storage, and integrity:

1. **Mandatory user-supplied BIOS (no HLE):** Add `Slot::FdsBios` (key `"fds-bios"`, exact length `8,192` bytes, mapped `$E000–$FFFF`) to [`crates/top-content/src/firmware.rs`][firmware]. Verify strictly by exact cryptographic hash (SHA-256 / SHA-1 catalogue; zero BIOS bytes committed to the repository). Missing or unrecognized BIOS fails preflight with a typed diagnostic; HLE BIOS substitution is prohibited.
2. **Normalized timed drive view across `.fds` and `.qd`:**
   - **fwNES (`.fds`):** Optional 16-byte `"FDS\x1A"` header followed by `N × 65,500` bytes/side (raw blocks 1–4 without physical gaps or CRC-16 bytes). The loader normalizes each side into the timed Quick Disk bit/byte stream by synthesizing deterministic hardware-accurate lead-in/inter-block gaps, `$80` block-start marks, and valid CRC-16 checksums.
   - **QD (`.qd`):** `N × 65,536` bytes/side containing stored 16-bit CRCs after each block. The loader preserves stored CRCs **verbatim as evidence** (including intentionally invalid CRCs used by copy-protection checks) rather than recalculating them.
3. **Machine identity binding:** FDS machine identity binds `(fds_bios_sha256, container_kind: FdsContainerKind, ordered_base_side_sha256s: Vec<[u8; 32]>)` alongside console/timing/seed/epoch fields.
4. **Delta sidecar bound to base:** All guest disk writes persist exclusively to a separate **delta sidecar** keyed by `(Family::Fds, base_image_sha256, container_kind)` storing modified side ranges/blocks relative to the immutable base image. The user's original `.fds`/`.qd` file is never modified in place.
5. **Confirmed-only durable writes:** Disk writes mark dirty side pages in `NFDS` state and flush to the host delta sidecar **only** at confirmed frame/session boundaries. Speculative run-ahead, rewind, and rolled-back execution frames must never write to host storage.
6. **Old-state load detach/replace policy:** Loading an older savestate (`Slot`, `Positional`, `File`, or rewind) detaches the live in-memory working disk view from any later confirmed host sidecar state and restores the exact disk working image/delta carried by the loaded state. Nothing is written to disk at load time; once execution on the loaded timeline produces confirmed durable writes, the confirmed writer atomically replaces the delta sidecar with the new confirmed delta (and preserves the immutable base image).
7. **Auto-swap off by default:** Side eject, flip, and insert are explicit timestamped host events (`HostEvent`). Automatic disk swapping is **disabled**; any future convenience auto-swap requires an explicit registered `HACK-NNNN` entry in [`docs/process/HACKS.md`][hacks] and [`docs/hacks/REGISTRY.toml`][hack-registry] (`default = false`, unconditionally refused under ADR-0005 claims).

#### 1.5 Deferred arcade hardware (`#315`, `#316`)

Nintendo Vs. System (`#315`, `RP2C03`/`RP2C04`/`RP2C05` RGB PPUs and dual-system boards) and PlayChoice-10 (`#316`, dual-monitor Z80 supervisor + INST-ROM) are out of scope for M-NES. Both are positively recognized during Stage-1 container validation and refused with typed diagnostics (`UnsupportedConsole::VsSystem { ppu, hardware }`, `UnsupportedConsole::PlayChoice10`).

---

### 2. New `DomainId::Nes`, half-master tick grid, and codebase audit

#### 2.1 Append-only `DomainId::Nes` and wire-tag allocation policy

On current `origin/main` ([`crates/top-time/src/lib.rs`][top-time]), `DomainId` occupies ten frozen wire tags:

| Tag | Variant | Family |
| ---: | --- | --- |
| `0` | `Md` | Mega Drive / 32X / SMS / GG / A2600 |
| `1` | `Cd` | Mega CD sub-bus |
| `2` | `Drive` | Mega CD drive |
| `3` | `Ngcd` | Neo Geo CD |
| `4` | `Ngp` | Neo Geo Pocket / Color |
| `5` | `NgMvs` | Neo Geo MVS |
| `6` | `NgAes` | Neo Geo AES |
| `7` | `Gb` | Game Boy / Game Boy Color |
| `8` | `Tdo` | 3DO |
| `9` | `Lynx` | Atari Lynx |

**Merge-time tag reservation rule:** This ADR intentionally **does not hardcode tag `10`** for `DomainId::Nes`. Concurrent family epics (such as [ADR-0028], which reserves `SnesMaster = 10` and `SnesApu = 11`) may claim `10` (and `11`) before `#531` merges. **`#531` claims the next free discriminant on `main` at merge time** (`10` if `#531` lands before SNES plumbing, `12` if after) and freezes it permanently across all codecs. The exact same append-only merge-time rule applies to:

- `top_bus::av::SourceId::NesPpu` (assigned `12` in [`crates/top-bus/src/av.rs`][av-rs]).
- `top_bus::guest::GuestCpu::Rp2a03` and `GuestCpu::Rp2a07` (currently `0..=5`, ending at `M65SC02 = 5` in [`crates/top-bus/src/guest.rs`][guest-rs]).

#### 2.2 Profile-local half-master tick grid (`M2-grid: ok`)

One `DomainId::Nes` tick equals **one half-master-clock period** (`2 × f_master`) of the active `NesTimingProfile`. As proven in `S-NES-SYS`, all nominal CPU, PPU, APU, φ1/φ2, and `M2` rising/falling edges fall on integer ticks with **zero off-grid edges** across all three regional timing profiles (including Dendy's odd `÷15` CPU divider and PAL's `19/32` `M2` duty):

| Quantity | NTSC (`RP2A03G` / `RP2C02G`) | PAL (`RP2A07` / `RP2C07`) | Dendy (`UA6527P ÷15` / `UA6538`) |
| --- | --- | --- | --- |
| Master crystal `f_master` | `236,250,000 / 11 Hz` (`≈ 21,477,272.73 Hz`) | `53,203,425 / 2 Hz` (`26,601,712.5 Hz`) | `53,203,425 / 2 Hz` (`26,601,712.5 Hz`) |
| Half-master tick grid `f_tick` | `472,500,000 / 11 Hz` (`≈ 42,954,545.45 Hz`) | `53,203,425 Hz` (exact integer) | `53,203,425 Hz` (exact integer) |
| CPU cycle (ticks, exact rate) | `24` (`19,687,500 / 11 Hz`) | `32` (`53,203,425 / 32 Hz`) | `30` (`3,546,895 / 2 Hz`) |
| `M2` high / internal φ2 edge | `+9..+24` (`15/24`) / `+12` | `+13..+32` (`19/32`) / `+16` | `U-1100` / `+15` (`15 + 15`) |
| PPU dot (ticks, exact rate) | `8` (`59,062,500 / 11 Hz`) | `10` (`10,640,685 / 2 Hz`) | `10` (`10,640,685 / 2 Hz`) |
| APU clock `f_CPU / 2` (ticks, rate) | `48` (`9,843,750 / 11 Hz`) | `64` (`53,203,425 / 64 Hz`) | `60` (`3,546,895 / 4 Hz`) |
| Raster geometry (dots × lines) | `341 × 262` (`89,342` full / `89,341` short) | `341 × 312` (`106,392` always) | `341 × 312` (`106,392` always) |
| Frame ticks (full / short) | `714,736` / `714,728` | `1,063,920` / — | `1,063,920` / — |
| Exact full-frame rate | `29,531,250 / 491,381 Hz` (`≈ 60.098478 Hz`) | `322,445 / 6,448 Hz` (`≈ 50.006979 Hz`) | `322,445 / 6,448 Hz` (`≈ 50.006979 Hz`) |
| Exact short-frame rate | `8,437,500 / 140,393 Hz` (`≈ 60.099150 Hz`) | — | — |
| Exact rendering mean frame rate | `39,375,000 / 655,171 Hz` (`≈ 60.098814 Hz`) | `322,445 / 6,448 Hz` (`≈ 50.006979 Hz`) | `322,445 / 6,448 Hz` (`≈ 50.006979 Hz`) |
| Canonical 48 kHz sample period | `39,375 / 44` ticks (`13,125 / 352` CPU cyc) | `709,379 / 640` ticks (`709,379 / 20,480` CPU) | `709,379 / 640` ticks (`709,379 / 19,200` CPU) |
| 48 kHz samples / frame (exact) | `31,448,384 / 39,375` (`≈ 798.689`) full; `4,492,576 / 5,625` (`≈ 798.680`) short | `61,900,800 / 64,489` (`≈ 959.866`) | `61,900,800 / 64,489` (`≈ 959.866`) |
| `u64::MAX` horizon | `≈ 13,608.39` Julian years | `≈ 10,986.93` Julian years | `≈ 10,986.93` Julian years |

- **Fixed-vsync window compatibility:** NTSC mean `60.098814 Hz` is `0.1647%` from `60 Hz`, and PAL/Dendy `50.006979 Hz` is `0.0140%` from `50 Hz`; both fall inside `top-runtime`'s `0.2%` fixed-vsync tolerance (`vsync_interval` in [`crates/top-runtime/src/pacing.rs`][pacing]).
- **Rational host tick rate in `top-runtime`:** Because NTSC `f_tick = 472,500,000 / 11 Hz` is a non-integer rational while [`Session::ticks_per_second`][runtime-session] currently returns integer `NonZeroU64`, `#531` adds `Session::ticks_per_second_ratio(&self) -> Ratio` (defaulting to `Ratio { numerator: self.ticks_per_second().get(), denominator: NonZeroU64::MIN }`) and updates `Pacer` and `cadence_locks` in [`crates/top-runtime/src/pacing.rs`][pacing] to pace from `Ratio` using `u128` arithmetic. Existing families keep identical behaviour; NTSC NES paces with zero rounding drift.

#### 2.3 Profile binding and foreign-domain rejection

`NesTimebase` binds a single `NesTimingProfile` (`Ntsc`, `Pal`, `Dendy`) and reserves `u64::MAX` as the terminal exclusive horizon:

- Every persisted savestate, movie header, netplay handshake, and replay receipt binds **`(DomainId::Nes, NesTimingProfile)`**. Comparing two `DomainId::Nes` timestamps produced under different timing profiles is a programming error identical in severity to comparing foreign domains and is rejected at every external/state/replay boundary before mutation.
- `NesTimebase::is_live(t)` returns `true` iff `t.domain == DomainId::Nes && t.edge < u64::MAX`.
- `NesTimebase::{cmp, align_up, align_after, to_ref_floor}` validate every operand's domain **before** any equality or same-tag fast path (including `cmp(foreign, foreign)` at equal numeric edges) and panic on foreign domains in **both** argument orders.
- Every other `Timebase` (`DomainTimebase`, `NgcdTimebase`, `NgpTimebase`, `NeoGeoTimebase`, `GbTimebase`, `TdoTimebase`, `LynxTimebase`) must reject `DomainId::Nes`.
- `Composition::reference_bounds` for `System<Nes>` accepts ordered `DomainId::Nes` endpoints (`from.edge <= target.edge < u64::MAX`) and rejects foreign or reversed bounds without mutating state.

#### 2.4 Codebase audit table for `DomainId::Nes` and `Family::Nes` / `Family::Fds` (`#531`)

Every shared touchpoint below was audited against `origin/main` and must be updated cleanly (typed errors, zero `panic!`/`todo!`, zero changes to non-NES wire encodings):

| Crate | Audited file(s) & functions / items | Required `#531` / M-NES contract |
| --- | --- | --- |
| `top-time` | [`crates/top-time/src/lib.rs`][top-time]: `DomainId`, `Time::nes(u64)`, `NesTimingProfile`, `NesTimebase`, all foreign `Timebase::is_live` tests | Append `DomainId::Nes` at next free tag; implement `NesTimebase` (`Ntsc`/`Pal`/`Dendy`); prove foreign-domain rejection in both orders across all timebases. |
| `top-bus` | [`crates/top-bus/src/observe.rs`][observe] (`domain_from_u8`, `domain_tests`), [`crates/top-bus/src/av.rs`][av-rs] (`SourceId`, `PixelCode` NES flag constants, `Field::write_vid2` untouched), [`crates/top-bus/src/guest.rs`][guest-rs] (`GuestCpu`, `GuestDiagnosticKind`) | Decode `DomainId::Nes` in `domain_from_u8` and reject unknown tags; append `SourceId::NesPpu` and `GuestCpu::{Rp2a03, Rp2a07}`; keep existing `VID2` bytes untouched. |
| `top-state` | [`crates/top-state/src/snapshot.rs`][snapshot] (`get_cut`, cut round-trip tests), [`crates/top-state/src/codec.rs`][codec] (`impl Pod for DomainId`) | Accept `DomainId::Nes` in `get_cut` (1-byte tag + BE `u64`) and `Pod for DomainId`; keep tags `0..=9` and `WIRE`/`PinDomain` unchanged; reject unknown tags before commit. |
| `top-host-api` | [`crates/top-host-api/src/observe.rs`][host-observe] (`DomainId` exhaustive tests/conversions), `AvInfo` | Re-export `DomainId::Nes` cleanly; expose exact rational `AvInfo::fps` (`39,375,000 / 655,171` NTSC mean, `322,445 / 6,448` PAL/Dendy). |
| `top-cart` | [`crates/top-cart/src/identify.rs`][identify] (`Family`, `Family::label`, `Family::frame_cut`, `ROM_EXTENSIONS`, `identify_md` line 198–199), [`crates/top-cart/src/nes/mod.rs`][S-NES-BOARD] | Append `Family::Nes` (`"NES / Famicom"`, `frame_cut() = 1`) and `Family::Fds` (`"Famicom Disk System"`, `frame_cut() = 1`); register `.nes`, `.unf`, `.unif`, `.fds`, `.qd`; keep `Foreign::OtherSystem("NES")` guard for MD/non-NES callers. |
| `top-content` | [`crates/top-content/src/identify.rs`][content-id], [`crates/top-content/src/archive.rs`][content-arch], [`crates/top-content/src/firmware.rs`][firmware] | Route NES/UNIF/headerless and FDS/QD through `top-cart::nes`; add `Slot::FdsBios` (`"fds-bios"`, 8,192 B, SHA-256/SHA-1 verified). |
| `top-session` | `crates/top-session/src/nes/` (new), `crates/top-session/src/lib.rs`, [`crates/top-session/src/debug/access_observer.rs`][shared-observer] pattern, `persistence.rs` | Implement `NesSession`, confirmed battery/FDS-delta writer, `NESV` v1 / `AUD1` digests, ADR-0005 gate, presentation pipeline, and non-generic `NesSharedObserver`. |
| `top-runtime` | [`crates/top-runtime/src/content.rs`][runtime-content], [`crates/top-runtime/src/session.rs`][runtime-session] (`ticks_per_second_ratio`), [`crates/top-runtime/src/pacing.rs`][pacing] (`Pacer`, `cadence_locks`) | Register `"nes"` / `"fds"` CLI/runtime family labels; generalize `Pacer`/`cadence_locks` to exact `Ratio` tick rate; enforce common ADR-0005 integrity gate. |
| `top-ui` | [`crates/top-ui/src/game_list/systems.rs`][ui-systems] (`System` enum, shelves, badges), `debugger/` | Add `"NES / Famicom"` and `"Famicom Disk System"` library systems with console/region badges; size NES event viewer to `341×262` / `341×312`. |
| `top-app` | [`apps/top-app/src/desktop/library_view.rs`][app-libview], `desktop/{cheats,compare,controls,performance}.rs`, `headless.rs`, `launch.rs`, `library/cache.rs`, `shading.rs` | Wire `Family::Nes` and `Family::Fds` across desktop launch, library cache, controls, cheats, compare, shading, and headless `top-run` (typed `Unsupported` until core cuts land). |
| `top-libretro` | [`crates/top-libretro/src/ffi.rs`][libretro-ffi] | Decline `Family::Nes` / `Family::Fds` cleanly without advertising extensions until a dedicated libretro core cut ships. |

---

### 3. VRC7 independent resonator clock (`#768` / C9)

Konami `VRC7` boards with expansion audio populated (*Lagrange Point*, `Mapper 85`, `expansion_audio == true`; silent on *Tiny Toon Adventures 2*, where the resonator and audio mix circuit are omitted per `S-NES-BOARD` §5.2) drive their internal OPLL (`YM2413`-derived) synthesizer from a **standalone `3.579545 MHz` ceramic resonator**, modeled at the exact nominal NTSC colorburst frequency `f_vrc7 = 315 / 88 MHz = 39,375,000 / 11 Hz` (`≈ 3,579,545.45 Hz`). Per [`crates/top-ym2413/src/lib.rs`][ym2413], one OPLL operator step consumes `4` master clocks (`f_vrc7 / 4`), and one full 18-step output sample consumes `72` master clocks (`f_vrc7 / 72 = 546,875 / 11 Hz ≈ 49,715.909 Hz`).

#### 3.1 Exact rational ratios (no LCM blowup, no second `DomainId`)

| Console timing profile | `f_tick` (half-master Hz) | Ticks / VRC7 clock (`1×`) | Ticks / OPLL step (`4×`, `top-ym2413` unit) | Ticks / OPLL sample (`72×`) |
| --- | --- | --- | --- | --- |
| **NTSC** (`RP2A03G`) | `472,500,000 / 11` | **`12 / 1`** (exact integer) | **`48 / 1`** (exact integer = 2 CPU cyc) | **`864 / 1`** (exact integer = 36 CPU cyc) |
| **PAL / Dendy** (`RP2A07` / `UA6527P`) | `53,203,425` | **`7,803,169 / 525,000`** (`≈ 14.863179`) | **`7,803,169 / 131,250`** (`≈ 59.452716`) | **`23,409,507 / 21,875`** (`≈ 1,070.148891`) |

- **Why not a common LCM grid?** On NTSC, `lcm(472,500,000 / 11 Hz, 39,375,000 / 11 Hz) = 472,500,000 / 11 Hz` (already exact `1:1` with the NTSC half-master grid since `1` VRC7 clock = `12` ticks). On PAL/Dendy, however, the exact LCM of `53,203,425 Hz` and VRC7 `39,375,000 / 11 Hz` is `lcm(585,237,675, 39,375,000) / 11 = 27,931,798,125,000 Hz` (`≈ 27.932 THz`, exact integer: `525,000 ×` PAL tick and `7,803,169 ×` VRC7 clock), which would collapse the `u64` horizon from `10,986` years to **`≈ 7.64` days** and bloat tick multipliers on every non-VRC7 game.
- **Why not a second `DomainId`?** Unlike the SNES S-SMP/S-DSP (which owns bidirectional CPU ports and readable timers), VRC7's audio registers `$9010` (address) and `$9030` (data) are strictly **write-only** with zero CPU-visible IRQ or readback.

#### 3.2 Rational step scheduler, same-tick order, and saved state (`NVRC` v1)

Schedule VRC7 as a sibling audio unit in `top-core::nes` directly on `DomainId::Nes` using exact integer remainder arithmetic (`u128`-validated, zero floats):

- Let `(P_step, Q_step)` be `(48, 1)` on NTSC and `(7_803_169, 131_250)` on PAL/Dendy (so `P_step / Q_step` half-master ticks = 1 four-clock `top-ym2413` OPLL step).
- Anchor cold boot at `resonator_step = 0`, `floor_tick = 0`, `phase_rem = 0`.
- Step `k` lies at exact rational console time `u128(k) * P_step / Q_step = floor_tick + phase_rem / Q_step` (`0 <= phase_rem < Q_step`), and executes at ceiling console tick `t_due(k) = floor_tick + u64::from(phase_rem != 0)`.
- Advancing from step `k` to `k + 1` is branch-free and exact: `floor_tick += (u64::from(phase_rem) + P_step) / Q_step` and `phase_rem = ((u64::from(phase_rem) + P_step) % Q_step) as u32`. All products stay well below `2^80` over millennia (`P_step < 2^23`, `Q_step < 2^18`).
- **Register-write busy window:** Writing `$9010` (address) or `$9030` (data) forwards an `audio_strobe` to the sibling VRC7 unit, advancing VRC7 through the write tick `t`, checking the official OPLL write-cooldown (**`12` VRC7 master clocks** / `3` operator steps after `$9010` and **`84` VRC7 master clocks** / `21` operator steps after `$9030`, per [`crates/top-ym2413/src/bus.rs`][ym2413-bus] lines 13–19 — equal to `6` and `42` NTSC CPU cycles at the exact 2:1 resonator-to-CPU ratio), and latching the write for subsequent steps `> t`.
- **Same-tick ordering at tick `t`:**
  1. Phase 1 closes any 48 kHz canonical PCM sample ending at `t` using the **old** held VRC7 stem.
  2. Phase 3 advances any VRC7 OPLL step due at `t` and updates the held VRC7 stem **before** Phase 4 commits a CPU `$9010`/`$9030` strobe at `t`.
  3. A CPU `$9010`/`$9030` write committed in Phase 4 takes effect on VRC7 steps strictly after `t`.
- **Saved state (`NVRC` v1):** Persists `resonator_step: u64`, `floor_tick: u64`, `phase_rem: u32`, `write_busy_clocks: u8`, `addr_latch: u8`, `held_stem: i16`, and the full `top-ym2413` VRC7 operator/envelope/phase/patch snapshot. Load validation checks `phase_rem < Q_step` and `u128(floor_tick) * Q_step + u128(phase_rem) == u128(resonator_step) * P_step` before mutating state.

---

### 4. Canonical intra-tick tie policy (`tie_rev = 1`) and `t−1 / t / t+1` witness table

#### 4.1 Deterministic phase order inside one half-master tick `t`

Every event on `DomainId::Nes` resolves according to one deterministic, versioned tie revision (**`tie_rev = 1`**). An exclusive cut at `T = t` stops strictly **before Phase 0**, leaving every phase at `t` pending.

| Phase at tick `t` | Due work and deterministic resolution |
| --- | --- |
| **0. Exclusive cut & host events** | Recognize an exclusive frame cut, run horizon, or pre-effect debugger stop before any mutation at `t`. If proceeding, apply accepted timestamped `HostEvent`s at `t` in acceptance order (pad/peripheral state, console reset assertion/release, exposed-jack hot-plug, FDS side eject/flip/insert). An accepted reset at `t` honors irrevocable CPU receipts per `top-6502` §9, clears DMA, resets CPU/APU (and PPU only on `Nes001`/`PalNes`, or board-wired Dendy), and retains absolute tick origin and 48 kHz audio grid. |
| **1. Audio integration & 48 kHz PCM closure** | Integrate held native Ricoh DAC (`pulse_q15 + tnd_q15`) and enabled expansion-audio stems over `[mixer.at, t)`. If a canonical 48 kHz boundary `B(i + 1) == t` lands here, divide by interval width, step the pinned Q16 DC-blocking HPF, emit stereo sample `i` from the **old** stems, and reset partial area before any Phase 2–4 mutation at `t`. |
| **2. PPU dot edge & bus/status/NMI latches** | When a PPU dot edge falls at `t` (every `8` NTSC / `10` PAL & Dendy ticks): advance raster `(line, dot)` (evaluating the NTSC odd-frame skip `(261, 339) -> (0, 0)` when rendering enabled); release the PPU warm-up write gate at first pre-render dot `0`; commit matured delayed 2nd `$2006` `t -> v` copies (3 dots), deferred `$2007` `v` increments (1 dot), and delayed `PPUMASK` enable transitions; execute scheduled BG/sprite/garbage fetches, publishing raw 14-bit address transitions via `board.observe_ppu_addr(addr14, m2)` (preserving `$3000–$3EFF` before CIRAM mirroring) and `/RD` strobes via `board.read_ppu` (updating MMC2/MMC4 post-fetch tile latches after sampling); run OAM clear/evaluation/RP2C07 forced refresh (lines 265–310) and sprite-0/overflow latches; set VBlank on `(241, 1)` (NTSC/PAL) or `(291, 1)` (Dendy) and clear VBlank/sprite-0/overflow on pre-render dot `1`; emit the canonical dot to `FrameSink`; update `ppu.nmi_low = vblank_flag && ppuctrl_nmi_en`. |
| **3. APU, board `M2`, expansion audio & VRC7 clocks** | **(a) CPU/APU cycle edge at `t`:** Advance APU timers (Triangle every CPU cycle; Pulse, Noise, and DMC rate timers every APU cycle — all DMC/Noise CPU-cycle table periods are even, so APU-cycle clocking uses the exact halved-load period, while `$4015` DMC load/disable countdowns decrement every CPU cycle), frame counter (steps 0–5, 3-cycle Frame IRQ window, delayed `$4017` mode reset & 2-cycle lockout, delayed `$4015` Frame IRQ clear on next APU cycle, buffered length-halt and length-reload commits), and DMC output unit / load & disable countdowns (raising `DmcDmaRequest::{Start, Abort}` to the DMA arbiter). Apply pending `$4016` `OUT0–OUT2` pins at the get-to-put boundary. Advance `board.tick_m2(m2_cycle)` (FME-7 16-bit counter, VRC4 scanline/cycle IRQ prescaler, MMC3 M2-low duration counter, FDS timer/drive) and advance M2-clocked sibling expansion-audio units (`Sunsoft5b`, `Vrc6`, `N163`, `Mmc5`, `FdsAudio`).<br>**(b) VRC7 resonator step due at `t`:** Advance `top-ym2413` OPLL step and update held VRC7 stem (preceding any Phase 4 `$9010`/`$9030` CPU write). |
| **4. Shared DMA arbiter & CPU `top-6502` receipt (`sample`, `effect`, `complete`)** | For an active CPU receipt (`grant = g`, `end = g + 24/32/30`):<br>— **`sample == t`:** Compute wire-OR `irq_low = apu.frame_irq() \|\| apu.dmc_irq() \|\| board.irq_asserted()`, read `nmi_low = ppu.nmi_low()`, and call `cpu.sample(id, t, Lines { irq_low, nmi_low, so_low: false })`.<br>— **`effect == t`:** Call `cpu.effect(id, t, ...)` once. Present every external access (`$0000–$FFFF`, excluding internal `$4015` read isolation) to `board.observe_cpu(addr, rw, data, m2)`. Resolve WRAM/PPU/APU/controller/cartridge readback (capturing read data before applying read-side effects once: `$2002` VBlank/`w` clear & dot-0/1/2 NMI race, `$2007` buffer refill & 6-dot read suppression, `$4015` Frame IRQ release & next-APU-cycle clear, `$4016/$4017` `/OE` shift edge) or commit writes (including `PPUDATA`/`PPUADDR`, `$4014` OAM DMA arm, `$4015` DMC IRQ clear + enable/disable delay, `$4017` immediate `irq_inhibit` + delayed mode reset pinned to `S-NES-APU` §6.2 polarity: **`+3` CPU cycles on GET / even, `+4` CPU cycles on PUT / odd**, Blargg `4-jitter`-verified Mesen2/ares/NESdev consensus — note `S-NES-SYS` §6's flipped parenthetical `+3 after put, +4 after get` is a known erratum to be corrected in `#531`, bus-conflict `AND`, and expansion-audio `audio_strobe()` forwarding).<br>— **`end == t`:** Call `cpu.complete(id, t)`, then arbitrate the next `Proposal` under strict DMA priority (**DMC > OAM > CPU**). If DMA requests halt and the proposal is eligible (`Proposal::would_read_now()` on 2A03/Dendy; `would_read_now() && logical_sync` on PAL 2A07), call `cpu.hold(id, lines)` (preserving `Proposal.id` and updating `SHX/SHY/SHA/TAS` held-dummy `pin_address`) and execute the DMA halt/dummy/align/get/put cycle (including 2A03/Dendy `$4000–$401F` split-register decode and repeated-read I/O strobes); otherwise call `cpu.grant(id, t, timing)`. |
| **5. Post-strobe line settle & frame-cut check** | Re-evaluate board `/IRQ` wire-OR and PPU `/NMI` after Phase 4 writes (visible to the CPU at its *next* legal sample edge, never retroactively to Phase 4's already-consumed sample). Advance the scheduler frontier to the earliest due event strictly before the exclusive target. |

#### 4.2 Mandatory `t−1 / t / t+1` witness table

Every collision class below must be verified at exclusive cuts `t − 1`, `t`, and `t + 1` around the tied instant `t` (using legal CPU/PPU alignments or fixture-controlled phase), asserting identical ordered receipts, registers, memory, `NESV` v1, and `AUD1` across uninterrupted, split, restored, and `Inspect`-armed runs:

| # | Collision class | Observable discriminator at `t−1` / `t` / `t+1` | Owning issue(s) |
| ---: | --- | --- | --- |
| 1 | **`$2002` read vs VBlank set / NMI suppression** | NTSC VBlank line 241: `$2002` read at dot `0` (`t−1` dot) returns bit 7 `= 0` and suppresses both VBlank set at dot `1` and `/NMI`; read at dot `1` (`t`) or dot `2` (`t+1` dot) returns bit 7 `= 1`, clears VBlank, and shortens `/NMI` before CPU recognition; dot `3+` reads `1` and still delivers `/NMI`. Verify `ppu_vbl_nmi` (`corpus/testroms/nes.sha256`). | `#604` |
| 2 | **`$2000` NMI enable vs VBlank flag** | Writing `$2000.7` `0 -> 1` while VBlank is already set immediately pulls `/NMI` low (including late VBlank, before pre-render dot `1`); writing `0 -> 1` at pre-render dot `1` (`t`) sees Phase 2 clear VBlank first so no `/NMI` asserts; writing `1 -> 0` before CPU sample aborts `/NMI`, while `1 -> 0` after CPU captures the falling edge leaves NMI pending. | `#604` |
| 3 | **`$2006` delayed `t -> v` & `$2007` mid-rendering read/write** | Second `$2006` write commits `t -> v` after 3 dots: landing at `t−1` before dot 257 horizontal copy gets overwritten by `t`'s horizontal reload; landing at `t` (dot 257) triggers the scroll-collision AND (`U-1114`); landing at `t+1` wins. Mid-rendering `$2007` triggers coarse-X + fine-Y increment regardless of `$2000.2`, respects 6-dot repeated-read suppression, and publishes raw `v` to `observe_ppu_addr`. | `#604` |
| 4 | **OAM DMA start (`$4014`) on GET vs PUT** | `$4014` write on GET vs PUT stalls CPU on first eligible read (`would_read_now()`): halt on GET adds a PUT alignment idle (**514** cycles total); halt on PUT transfers immediately (**513** cycles). Preceding write cycles (e.g., RMW `INC`/`ASL` second write or stack pushes) complete before halt. | `#591` |
| 5 | **DMC load / reload vs OAM DMA overlap** | `$4015.4 = 1` schedules load halt `+4` cycles after GET write / `+3` after PUT write; playback reload halts on PUT after buffer handoff. When DMC and OAM both request GET, **DMC wins** and OAM skips its PUT (+2 cycles normal, +1 on penultimate OAM PUT, +3 on final OAM PUT). `$4015.4 = 0` disable delay (`+2` GET / `+3` PUT) aborts before halt (0 stolen) or after 1 halt cycle (1 stolen). Verify `sprdma_and_dmc_dma` & `AccuracyCoin`. | `#591`, `#610` |
| 6 | **DMA repeated-read strobes & `$4000–$401F` split-register decode** | Held read on `$2002`/`$2007`/`$4016`/`$4017` produces visible halt/dummy/align strobes on 2A03/Dendy (respecting 6-dot `$2007` suppression; contiguous `/OE` on NES-001/101/AV Famicom vs M2 per-cycle `/OE` on `FamicomRf`, e.g., `$4016` held + DMC GET `$C016` yields 0 extra clocks on NES-001 vs 4 on `FamicomRf`; `$4015` split decode returns APU status and acks Frame IRQ). On PAL `RP2A07`, DMA waits for `logical_sync` so operand reads avoid repeats. Verify `dmc_dma_during_read4` & `read_joy3`. | `#591` |
| 7 | **`SHX`/`SHY`/`SHA`/`TAS` DMA hold on `D(Q)` vs operand** | Holding `D(Q)` (`t`) latches held-dummy state: repeated wait reads drive final write address and the store writes unmasked `G` (`$0F` in `top-6502` §8 witness). Holding the preceding operand (`t−1`) or releasing with zero hold on `D(Q)` (`t+1`) leaves `G & H` masking intact. | `#591` |
| 8 | **`$4015` read-clear vs Frame IRQ 3-cycle window & DMC IRQ** | 4-step Frame IRQ drives steps 3/4/5 (`29,828`/`29,829`/`29,830` NTSC; `33,252`/`33,253`/`33,254` PAL): reading `$4015` on `29,828` or `29,829` returns bit 6 `= 1` but the next step re-sets bit 6 and `/IRQ`; reading on `29,830` returns `1`, releases `/IRQ`, and clears bit 6 on the next APU cycle (`+1` GET / `+2` PUT). `$4015` read never clears DMC IRQ; `$4015` write clears DMC IRQ first, then updates enables. Verify `apu_test` & `AccuracyCoin`. | `#610` |
| 9 | **MMC3 filtered `A12` rising edge & `$C001` zero-reload variants** | Rising `A12` (`0 -> 1`) after `< 3` M2-low edges (`t−1`) is ignored; at `>= 3` M2-low edges (`t`, including manual `$2006`/`$2007` toggles during blank) clocks counter. With `irq_latch == 0`: Submapper 0 (Sharp B/C) asserts `/IRQ` on both explicit `$C001` reload and automatic zero reload; Submapper 4 (`MMC3A`/NEC) asserts `/IRQ` only on explicit `$C001` reload (or `1 -> 0` decrement), never on automatic zero reload. Verify `mmc3_test_2` & `mmc3_irq_tests` (seam exercised earlier by `#596`'s MMC3 stand-in). | `#647` |
| 10 | **VRC4 / FME-7 cycle IRQ edge vs CPU acknowledge** | FME-7 counter `$0000 -> $FFFF` at Phase 3 of `t` asserts `/IRQ`: CPU `cmd $D` write at `t−1` stops/acks before underflow; at `t` Phase 4 acks the newly raised IRQ so next CPU sample sees cleared `/IRQ`; at `t+1` CPU already sampled `/IRQ`. VRC4 scanline (`prescaler -= 3`, `+341` on `<= 0`) and cycle modes test `$FF -> irq_latch` wrap vs `$F002`/`$F003` ack at `t−1 / t / t+1`. | `#661`, `#667` |
| 11 | **VRC7 resonator tick vs mixer commit & `$9010`/`$9030` write** | At `t == B(i + 1)` coinciding with a VRC7 OPLL step and CPU `$9030` write: Phase 1 closes sample `i` on the old VRC7 stem; Phase 3 advances the OPLL step and updates the held stem for `>= t`; Phase 4 commits `$9030` for VRC7 steps `> t`. Verified on both NTSC (`48/1`) and PAL/Dendy (`7,803,169 / 131,250`). | `#768` |
| 12 | **Exclusive frame cut vs odd-frame dot skip & mid-frame rendering toggle** | Frame cut (`frame_cut = 1`) at exclusive start of VBlank line 241 dot 1 (NTSC/PAL) or 291 dot 1 (Dendy), before `/NMI` becomes pending. Disabling rendering before `(261, 339)` inhibits NTSC odd-frame skip (89,342 dots instead of 89,341): `System<Nes>::next_frame_cut` (new API following [ADR-0027] precedent) keeps its original target, sets `FieldInfo::aligned = false`, retains partial line fragments and contiguous PCM, and realigns on the next prediction. | `#531`, `#604` |

---

### 5. Canonical video and audio

#### 5.1 Canonical video and versioned `NESV` v1 evidence encoding

- **Bus integration without changing existing `VID2` bytes:** Append `top_bus::av::SourceId::NesPpu` (at next free merge-time discriminant) and define NES-local `PixelCode(u32)` fields so `FieldWriter` and `FrameSink` work unchanged:
  - `bits 0..=5`: 6-bit post-grayscale palette code (`0..=63`, after `PPUMASK.0` bitwise `& $30`).
  - `bits 6..=8`: 3 logical emphasis bits (`bit 6 = Red`, `bit 7 = Green`, `bit 8 = Blue`), already normalized from regional `PPUMASK[7:5]` order (`R,G,B` on `RP2C02G`; `G,R,B` on `RP2C07`/`UA6538`).
  - `bit 18`: `PixelCode::SOURCE_BLANK` (`1` = timed blanking interval: HSync/VSync/porch/burst or RP2C07 black encoder gate; `0` = driven colour sample). Per `S-NES-PPU` §10, any driven backdrop or driven forced-blank colour sample keeps `bit 18 == 0`, distinct from timed blanking (`bit 18 == 1`).
  - `bit 19`: `PixelCode::NES_BACKDROP` (`1` = driven backdrop / border / forced-blank palette sample; `0` = active picture pixel; `0` when `SOURCE_BLANK == 1`).
  - `bit 20`: `PixelCode::NES_BORDER_GRAY` (`1` = RP2C02 dot-326 one-dot grayscale backdrop pulse).
  - `bits 24..=30`: `SourceId::NesPpu as u32` (ADR-0030). Bit 31 stays clear.
  - **`VID2` invariance guarantee:** `Field::write_vid2` in [`crates/top-bus/src/av.rs`][av-rs] is **never modified**; every existing family's `VID2` byte stream remains byte-for-byte identical.
- **Versioned NES video evidence format (`NESV` v1, XXH64 seed 0):** Canonical NES video digests hash a dedicated big-endian stream carrying raster timing metadata (so carrier phase and odd-frame skip participate in canonical verification without storing a per-line phase table):

```text
NESV := "NESV" || version:u8(1) || timing_profile:u8 || parity:u8 || aligned:u8
        || short_frame:u8 || phase_origin_mod12:u8 || pal_v_polarity:u8
        || nlines:u32
        || for each line in emission order:
             raster:u16 || nspans:u32
             || for each span:
                  start_ticks:u32 || period_ticks:u32 || count:u32
                  || count * dot_code:u16
```

  where each 16-bit big-endian `dot_code` packs:
  - `bits 0..=5`: 6-bit post-grayscale colour index (`0..=63`)
  - `bits 6..=8`: 3 logical R/G/B emphasis bits (`bit 6 = R`, `bit 7 = G`, `bit 8 = B`)
  - `bits 9..=10`: explicit dot-class tag: `0 = ActiveDriven`, `1 = BackdropDriven`, `2 = Blanking`, `3 = GrayscaleBorderPulse`
  - `bits 11..=15`: `0` (reserved in v1).

- **Full raster vs active aperture, crop, and aspect:**
  - Core emits the full raster (`341×262` NTSC, `341×312` PAL/Dendy) with logical active aperture **`256×240`**.
  - Default host overscan crop (**8 top and 8 bottom lines** -> `256×224` on NTSC) is strictly a **presentation setting** in `top-session`, never inside `top-core`.
  - Pixel aspect ratio (derived from Rec. 601 progressive line rates divided by each PPU's exact dot clock): **`8:7`** on NTSC (`(10 / 11) × (13,500,000 / 2) / (59,062,500 / 11) = 8 / 7 ≈ 1.142857`, giving `128:105` DAR at `256×240` and `64:49 ≈ 1.306` at `256×224` cropped) and **`2,950,000 / 2,128,137`** (`≈ 1.386189`, from Rec. 601 / ITU-R BT.470 288p square-pixel line rate `(59 / 54) × (13,500,000 / 2) = 7,375,000 Hz` divided by `RP2C07` dot clock `10,640,685 / 2 Hz`, with `11:8` available as an optional presentation preset) on PAL/Dendy.
- **Zero-array deterministic colour-subcarrier phase:** Per `S-NES-PPU` §10, carrier phase at any dot is reconstructed purely from saved scalar timing state: `phase_origin_mod12` (elapsed half-master ticks since phase origin `mod 12`, advancing `+8` per NTSC dot, `+10` per PAL/Dendy dot, `+4` per full NTSC line, `+2` per PAL/Dendy line, `0` on an omitted odd-frame dot, unaffected by mid-line `PPUMASK` writes), `frame_parity`, `short_frame`, and PAL alternating V-line polarity (`−3` carrier ticks on alternating lines). No per-line phase array is stored in core state or evidence.
- **Presentation-only video transforms:** Versioned generated RGB palette (derived from documented `RP2C02`/`RP2C07` signal levels, taste call reviewed at C6), external `.pal` import (192-byte 64-entry or 1,536-byte 512-entry with emphasis), and optional NTSC composite/artifact filter live strictly in `top-session` / `top-enhance` downstream of `NESV` v1. Provisional Dendy composite border/phase geometry (`U-1117`) affects composite presentation only and never alters core PPU fetch, hit, or mapper timing.

#### 5.2 Canonical integer audio (`ADR-0005 §4`)

Adopt `S-NES-APU` §8 verbatim in `top-apu` and `top-audio::nes` (`#![no_std]`, `#![forbid(unsafe_code)]`, `#![deny(clippy::float_arithmetic)]`):

1. **Exact integer non-linear Ricoh DAC (`S = 32,767`):**
   - **Pulse group (`PULSE_LUT: [u16; 31]`, 62 B):** `pulse_q15(0) = 0`; for `p = p1 + p2` in `1..=30`, `pulse_q15(p) = (32_767 * 2_397 * p + den / 2) / den` where `den = 203_200 + 2_500 * p` (`0..=8,470`, exact `u32`, `<= 0.5 LSB`).
   - **TND group (exact `u64` rational, 0 B table or identical `const` 64 KiB memo):** For `(t, n, d) != (0, 0, 0)`:
     ```text
     N   = t * 277_111_758 + n * 186_242_826 + d * 100_706_707
     den = 227_979_843_306_600 + 10_000 * N
     tnd_q15(t, n, d) = ((523_583_893 * N + (den >> 1)) / den) as u16
     ```
     Every intermediate fits strictly inside `u64`; exhaustive check over all `32,768` states proves **`max_err = 0.499951 LSB <= 0.5 LSB`** and peak combined sum `8,470 + 24,297 = 32,767 <= i16::MAX`. (Blargg's 203-entry 1D approximation with `424.9 LSB` error is rejected.)
2. **Per-channel debugger stems:** `top-apu` emits `(duration_cpu_cycles, ApuStems { pulse1, pulse2, triangle, noise, dmc })`. `top-audio::nes` exposes per-channel native and expansion stems through `AudioTap` / `Mux` for debugger scopes and music tools while always computing canonical `AUD1` from the coupled non-linear Ricoh DAC (preserving DMC-induced triangle/noise volume ducking).
3. **Console expansion-audio routing and `mixer_rev = 1`:** Stock `FamicomRf`, `AvFamicom` (pins 45/46 audio loop), and `Dendy` mix enabled board expansion audio (`Sunsoft 5B`, `VRC6`, `VRC7`, `MMC5`, `N163`, `FDS`). Stock `Nes001` and `Nes101` mute cartridge expansion audio (unless the isolated explicit `nes001_exp_audio_mod` profile is chosen). `mixer_rev = 1` (plus expansion-audio balance revision when C9 lands; `U-1130`) is part of machine identity.
4. **Exact rational 48 kHz signed stereo conversion:**
   - Sample `i` integrates over `[B(i), B(i + 1))` where `B(n) = floor(u128(n) * 39_375 / 44)` (NTSC) or `floor(u128(n) * 709_379 / 640)` (PAL & Dendy), using `i64` box-area integration weighted by exact half-master ticks (naturally averaging ultrasonic `t < 2` triangle cycles near `7.5`).
   - Apply one pinned deterministic **Q16 first-order DC-blocking HPF** (`90 Hz` nominal at 48 kHz, `a = 64_768 / 65_536`), duplicate mono to `[left, right]`, and saturate once to `[i16; 2]`.
   - Persist `index`, `at`, `phase_rem` (`< 44` NTSC / `< 640` PAL & Dendy), `partial_area: i64`, `interval_ticks: u32`, held stems, and Q16 HPF `x_prev`/`y_prev` (`i64`) in chunk `NESM`. Console-specific analog RC filters (37 Hz / 90 Hz / 440 Hz HPF, 14 kHz LPF; `U-1130`) live strictly in `top-enhance` presentation, outside `AUD1`.

---

### 6. Board-trait seam and staged loader (Plan D4 / D6)

#### 6.1 Closed-enum board contract (`top-core::nes`)

Dispatch cartridge operations through a **closed enum (`NesBoard`)** over concrete board structs — zero `dyn Trait` vtable indirection per CPU or PPU fetch. The contract from `S-NES-BOARD` §3 accommodates `MMC3`, `MMC5`, and `FDS` from day one without changing core bus signatures:

- **CPU observation vs ownership:** `observe_cpu(addr, rw, data, m2_cycle)` fires on **every** externally visible CPU access across `$0000–$FFFF`, explicitly including `$2000–$2002` (mirrored through `$3FFF`) for `MMC5` PPU snooping, and excluding internal `$4015` read isolation. Ownership and readback are strictly separate: `read_cpu(addr, open_bus, m2_cycle)` returns `Driven(u8) | Partial { value, mask } | OpenBus` for `$4020–$FFFF`, and `write_cpu(addr, val, m2_cycle)` applies board bus-conflict bitwise `AND` (`val & rom_byte`) before latch commit when `bus_conflicts == true`.
- **PPU address observation vs data routing:** `observe_ppu_addr(addr14, m2_cycle)` fires on **every** 14-bit PPU address-pin transition — including address-only transitions (`$2006` 2nd write, `$2007` increment, rendering-off return to `v`) and preserving raw `$3000–$3EFF` before CIRAM mirroring (`MMC3` `A12` filtering). Separate `/RD`/`/WR` strobes (`read_ppu` / `write_ppu`) route CHR-ROM/RAM, `CIRAM A10`/`/CS`, `MMC5` ExRAM/fill/substituted attributes, and post-fetch `MMC2`/`MMC4` tile latches (updating *after* the triggering byte is sampled).
- **M2 timestamps, `/IRQ`, `peek`, persistence, and sibling audio:** `tick_m2(m2_cycle)` passes monotonic `u64` CPU `M2` counts; `irq_asserted() -> bool` feeds the active-low `/IRQ` wire-OR; `peek_cpu`/`peek_ppu` are strictly side-effect-free (zero latch flips, zero A12/IRQ clocks, zero FDS head motion); `nvram_dirty` tracks non-volatile dirty pages for confirmed-only host flushes; and `audio_strobe()` forwards expansion-audio register writes and `M2` ticks to sibling audio units owned by `top-core::nes` (`top-ay`, `top-ym2413`, `Vrc6`, `N163`, `Mmc5`, `FdsAudio`) so `top-cart` stays arch-lint clean.

#### 6.2 D6 staged loader (`top-cart::nes` + `top-content`)

One pure staged resolver serves library scan, desktop open, headless `top-run`, and future libretro:

1. **Stage 1 — Container validation & refusal:** Classify `NesContainer::{Ines1, Nes2, Unif, Headerless}` (strictly cryptographic SHA-256/SHA-1 match for headerless — never size/vector heuristics; archaic/dirty iNES `$0C–$0F != 0` sanitized to 4-bit mapper with warning; NES 2.0 validates shift `15` refusal, exponent `< 60` without silent clamp, and misc ROM count byte 14). Route `FDS`/`QD` (`FDS\x1A` / `\x01*NINTENDO-HVC*`) to the `Family::Fds` loader, and `NSF`/`NSFe`/`STBX` audio/study containers outside cartridge execution (`S-NES-BOARD` §2). Preserve [`crates/top-cart/src/identify.rs`][identify] lines 198–199 (`Foreign::OtherSystem("NES")`) for non-NES callers and return `Foreign::OtherSystem` / `InvalidImage` for anything NES cannot validate.
2. **Stage 2 — Independent `Timing` and `Console` resolution:** Resolve `NesTimingProfile` (`Ntsc`, `Pal`, `Dendy`; `MultiRegion` resolves to `Ntsc` unless overridden) and `NesConsoleProfile` orthogonally in strict precedence order:
   1. **Explicit user choice** (per-game override or host selection).
   2. **Verified hash correction** (keyed by full PRG+CHR payload SHA-256), strictly scoped to hardware metadata fields (`board`/`mapper`/`submapper`, `timing`, `console`, `mirroring`, `prg_ram_bytes`, `prg_nvram_bytes`, `chr_ram_bytes`, `chr_nvram_bytes`, `battery`, `bus_conflicts`, `expansion_audio`, `default_expansion_device` — never ROM bytes). Governed by the **[ADR-0015] A-SG two-tier policy**: *board-evidence exceptions* (backed by PCB/NesCartDB/No-Intro/MAME records) vs *provisional compatibility exceptions* (allowed only when no structural rule can decide, recording SHA-256, build/issue, failure/recovery class, and linked unknown, labelled "chosen by compatibility exception" in UI/logs, and retired upon PCB confirmation, structural rule coverage, or non-reproduction).
   3. **NES 2.0 header bytes 7 (+13), 12, and 15** (or UNIF `TVCI`): byte 12 selects timing; byte 15 Famicom-only vs NES-only expansion devices select Famicom vs NES console.
   4. **Deterministic default:** Japan metadata or `expansion_audio == true` -> **`FamicomRf`** (`AvFamicom` is selected via explicit user override or board-specific metadata, because hardwired pads, mic, `/OE` clocking, and expansion-audio tap placement are identity-relevant); `Pal` -> `PalNes`; `Dendy` -> `Dendy`; otherwise `Nes001`. **Never inspect filenames** (`(E)`, `(J)`, `(Vs)`) for timing or console identity.
3. **Stage 3 — Board selection & provenance:** Validated explicit override (atomic geometry error on mismatch) > `HashVerified` / `Nes2Header` / `UnifBoard` > legacy iNES 1.0 fallback explicitly tagged **`Inferred`** (e.g., Mapper 34 `BNROM`/`NINA-001`, submapper-0 bus-conflict defaults, VRC2/4 submapper-0 combined-OR pin decode).
4. **Stage 4 — Typed diagnostics:** Return structured variants (never silent NROM fallback): `UnsupportedConsole::VsSystem` (`#315`), `UnsupportedConsole::PlayChoice10` (`#316`), `UnsupportedConsole::Extended(u8)`, `UnsupportedBoard`, `UnsupportedSubmapper` (e.g., MMC3 unknown submappers `2`, `5..15`), `UnsupportedPeripheral`, `InvalidImage`, and `Foreign::OtherSystem`.

---

### 7. Identity, state, replay, and movies

#### 7.1 Immutable machine identity

Following [ADR-0003], compatibility identity binds:

- Composition (`System<Nes>`), `NesConsoleProfile`, `NesTimingProfile`, `NesApuRevision`, `nes001_exp_audio_mod`, `tie_rev = 1`, `frame_cut = 1`, `mixer_rev = 1`, `behaviour_epoch = 1`, and schema version.
- Power-on RAM fill policy (`Zero` / `AllOnes` / `SeededRandom`) plus recorded durable 64-bit seed (cold boot only; initial CPU/APU GET/PUT phase and PPU alignment are deterministic from this seed; `U-1105`, `U-1147`).
- Media identities: full canonical payload SHA-256, ordered patch-chain digests (base, patches, final result), container kind, resolved `BoardId` (mapper + submapper + variant), mirroring, PRG/CHR RAM & NVRAM byte sizes, `battery`, `bus_conflicts`, `expansion_audio`, default peripheral topology, and active hacks. For FDS: verified `Slot::FdsBios` SHA-256 + ordered base disk-side SHA-256s + `FdsContainerKind` (`fwNES` vs `QD`).
- Filenames, host paths, and resolver provenance (`HashVerified` vs `Inferred`) remain diagnostic metadata only.

#### 7.2 `Slot`, `Positional`, `File`, atomic rejection, and append-only chunks

- **`Slot`:** Same-instance scalar continuations + stamped memory pages at any exclusive `DomainId::Nes` cut (mid-hold, mid-DMA, mid-line, mid-sample).
- **`Positional`:** Fixed-size per resolved machine for rewind and private run-ahead checkpoints.
- **`File`:** Compatibility identity header first, versioned 4-byte chunks by stable instance path and memory block key, checksums, ROM/BIOS/FDS bases referenced by SHA-256 only (zero copyrighted bytes in state files).
- **Staged atomic rejection (`preserves_state_on_load_failure == true`):** Decode and validate identity, timing/console profile match, epoch, chunk versions, lengths, checksums, `DomainId::Nes` cut bounds, CPU/DMA/PPU/APU/mixer/VRC7 phase invariants (`phase_origin_mod12 < 12`, `mixer.phase_rem < 44` or `< 640`, `vrc7.phase_rem < Q_step`, valid `top-6502` receipt edges, valid board bank indices) **before** mutating any live machine field, output cursor, observer state, or durable save buffer.

Proposed append-only 4-byte chunk family (verified distinct from all 58 tags in [`schemas/*.lock`][schema-lock] and every existing ADR; `top-6502` reuses its existing frozen `6502` v1 chunk):

| Chunk tag | Ver | Owner / cut | Persisted state and stamped memory blocks |
| --- | ---: | --- | --- |
| `NESB` | `1` | `#531` / `#591` | Cut (`DomainId::Nes`), console/timing/rev tags, `M2` cycle counter, DMA arbiter (GET/PUT phase, OAM/DMC halt/align/dummy/reload/abort, `$4014` page, split-decode latch), external/internal open bus, `$4016/$4017` `OUT0–OUT2`, pad shift registers & `/OE` state, host event queue/cursors, keyed `2 KiB` WRAM block. |
| `6502` | `1` | Existing (`top-6502`) | Ricoh `Rp2a03`/`Rp2a07` profile, registers, micro-op phase, `Proposal`, hold/held-dummy flag, open/closed `Receipt` (`grant`, `timing`, captured `data`/`lines`). |
| `NESP` | `1` | `#604` | PPU raster `(line, dot, frame_parity)`, `v/t/x/w`, `PPUCTRL`/`PPUMASK`/`PPUSTATUS`, `OAMADDR` (cleared to `0` on PPU reset in the emulation contract vs Blargg NTSC retention measurements, `U-1112`), warm-up gate, delayed `$2006`/`$2007` timers, read buffer & 6-dot suppression, I/O latch + per-bit frame ages, `phase_origin_mod12`, PAL V-polarity, OAM eval/row aging, keyed `2 KiB` CIRAM, `256 B` primary OAM, `32 B` secondary OAM, `32 B` palette blocks. |
| `NESA` | `1` | `#610` | Pulse 1/2, Triangle, Noise LFSR, DMC reader/buffer/shifter/load & disable delays, frame counter step/jitter/lockout/IRQ latches, buffered length halt/reload latches. |
| `NESM` | `1` | `#610` | Canonical 48 kHz integer mixer (`index`, `at`, `phase_rem`, `partial_area: i64`, `interval_ticks`, held native/expansion stems, Q16 HPF `x_prev`/`y_prev`). |
| `NESC` | `1` | `#632` / `#639` / `#647` / `#656` / `#661` / `#667` (`#678` codec) | Closed-enum board tag, PRG/CHR bank registers, mirroring, MMC1 write `M2` stamp, MMC3 A12 M2-low filter / MC-ACC prescaler / IRQ state, VRC4/FME-7 IRQ counters, MMC2/4 tile latches, keyed PRG-RAM / PRG-NVRAM / CHR-RAM / CHR-NVRAM / ExRAM blocks & dirty flags. |
| `NVRC` | `1` | `#768` | VRC7 independent resonator clock (`resonator_step`, `floor_tick`, `phase_rem`, `write_busy_clocks`, `addr_latch`, `held_stem`) + `top-ym2413` OPLL state. |
| `NEXP` | `1` | `#749` (`#757` / `#768` / `#775` / `#792` / `#799`) | Sibling expansion-audio synth state (`Sunsoft5b`, `Vrc6`, `N163`, `Mmc5`, `FdsAudio`). |
| `NFDS` | `1` | `#855` (provisional pending `#853`) | FDS RAM adapter registers, disk IRQ timer, motor/head/byte cursor, mounted side, keyed `32 KiB` PRG-RAM, `8 KiB` CHR-RAM, and working disk-side delta blocks. |

**Non-NES preservation rule:** [`schemas/*.lock`][schema-lock] (currently covering MD, 32X, MCD, SMS/GG, A2600, NGP, NGCD, and Neo Geo) and [`crates/top-core/tests/standalone_ids.rs`][standalone-ids] (covering MD, 32X, MCD, A2600, NGP, NGCD, Neo Geo, and shared `top-6502` at the time of this decision) remain byte-for-byte identical for all existing families. NES rows append only as each chunk lands (`#678` and per-device cuts). The A2600 witness now lives in [its own module](../../crates/top-systems/tests/standalone_ids/a2600.rs).

#### 7.3 Movies, rewind, run-ahead, and durable-write isolation

- **Movies record timestamped host events, NEVER guest `$4016` strobes:** Movie streams store ordered `(DomainId::Nes tick, acceptance_ordinal, HostEvent)` records covering pad/peripheral state transitions, console reset, exposed-jack hot-plug, and FDS side eject/flip/insert. Clocking movie frames by guest `$4016` strobes is forbidden: NES software polls `$4016` zero, one, or multiple times per frame (including lag frames and DPCM double-reads), whereas timestamped host events reproduce every polling race, mid-frame Zapper/pad read, and DMA corruption bit-identically.
- **Confirmed durable writes only:** Battery-backed PRG-NVRAM / CHR-NVRAM (`.sav`) and FDS delta sidecars flush exclusively from confirmed frames. Speculative run-ahead, rewind, reverse-step, and rolled-back debugger passes hold zero durable-write authority.

---

### 8. ADR-0013 debugger stop/replay and `SharedObserver` budget

- **Exact probe sites & same-tick stop order:** Instrument `Insn`, `Before`, `After`, `InsnEnd`, `Accept`, `HandlerEntry`, `BusGrant`, `Application`, `LineStart`, and `FieldEnd` on `DomainId::Nes`. Widen `StopSite::LineStart { raster }` from `u8` to `u16` in [`crates/top-core/src/exec.rs`][Composition] (memory-only debugger API, zero state-schema or wire impact; landed in `#531` / `#707`) so PAL/Dendy scanlines `256..=311` fit without truncation. Ties at equal cut sort by canonical source rank: Ricoh CPU (`rank 0`), DMA arbiter, PPU, APU, cartridge board, VRC7/expansion units, then stable rule ID.
- **In-flight CPU/DMA receipt preservation:** Because `top-6502` separates `Proposal`, `hold`, `grant`, `sample`, `effect`, and `complete` on a serializable `Receipt` ([`crates/top-6502/src/bus.rs`][6502-bus]), stopping and resuming at any intermediate tick (including mid-hold during OAM/DMC DMA or between `grant` and `effect` of a `$2002`/`$2007`/`$4015`/`$4016` access) executes each strobe and line sample **exactly once** under [ADR-0013] §§3 and 5. Pre-phase stops carry one-use resume suppression keys; post-effect and post-commit stops advance to strict successor `t + 1` on `DomainId::Nes` with zero resume waiver.
- **Recovery slots & prefix retention:** `NesSession` owns reusable `recovery` and `at_ceiling` `Slot`s, keeps the field's `[F, S)` video/audio prefix immutable while staging `[S, T)`, and rewinds observer (`Rewind::Mark`) and effect-journal marks atomically on replay or fault.
- **Strictly side-effect-free `peek`:** Debugger reads across CPU space (`$0000–$FFFF`), PPU space (`$0000–$3FFF`), primary/secondary OAM, palette RAM, APU registers, cartridge PRG/CHR/ExRAM, and FDS disk buffers must produce **zero** side effects — never clearing `$2002` VBlank/`w`, never refilling `$2007` or incrementing `v`, never clearing `$4015` Frame IRQ, never clocking `$4016/$4017` pad shifters, never flipping `MMC2`/`MMC4` latches, and never clocking `MMC3` `A12` or `FDS` head position.
- **Profile-sized event viewer:** The PPU/CPU event viewer grid sizes dynamically to the active `NesTimingProfile` (`341×262` NTSC or `341×312` PAL/Dendy).
- **`CONTRIBUTING.md` scheduler-instantiation budget:** Per [`CONTRIBUTING.md`][contributing] (`lto = "fat"`, `codegen-units = 1`), `Play` compiles out all observation hooks with zero overhead and zero extra generic `Observer` instantiations. All NES debug collectors (6502 debugger, PPU/nametable/OAM/palette viewer, event viewer, APU/expansion scopes, CDL, memory viewer, guest diagnostics) route through **one non-generic `NesSharedObserver` multiplexer** in `top-session` (following [`SharedObserver`][shared-observer]), yielding at most one stable `Inspect` instantiation of `System::run_stoppable` / `run_with_output` regardless of active collector combinations and leaving Mega Drive baseline scheduler symbol counts untouched.

---

### 9. ADR-0005 integrity classification and common gate

Enforce **one dispatch-time integrity gate** in `top-session` and `top-runtime` across every frontend (desktop, headless `top-run`, MCP, future libretro) — never in UI code alone. Claim admission (`Hardcore`, `Ranked`, `Verify`) is refused atomically whenever any disallowed feature, active cheat, or pending debugger mutation handle is present.

| ADR-0005 class | NES / Famicom / FDS options and operations | Integrity claims (`Hardcore`, `Ranked`, `Verify`) |
| --- | --- | --- |
| **Final presentation** | Versioned generated palette (`#683`), external `.pal` import, NTSC composite/artifact filter, console RC analog EQ filter (`top-enhance`), overscan crop (default 8 top/bottom lines), `8:7` NTSC / `2,950,000:2,128,137` PAL PAR aspect ratio, integer/CRT shaders, fixed-vsync / VRR presenter, monitor-only per-channel mute (downstream of `AUD1`) | **Admitted** (downstream of `NESV` v1 / `AUD1`; zero core reach). |
| **Informed presentation** | Nametable / OAM / palette / PPU event-viewer overlays, hitbox/CDL overlays, live APU/expansion stem visualizers | **Refused** under all claims (requires leaving claims mode). |
| **Content** | Verified cartridge ROM / FDS base disk + verified `Slot::FdsBios`, header-aware `IPS`/`BPS`/`UPS` soft patches (`#694`: never apply a headered patch to a headerless body or vice versa; patched bytes re-enter D6 Stage 1) resolved by `top-content` into virtual image (base + patch chain + final SHA-256) | **Admitted** under the resulting content identity and claim media allowlist. |
| **Configuration** | Stock console profile (`Nes001`, `Nes101`, `FamicomRf`, `AvFamicom`, `PalNes`, `Dendy`), timing profile, CPU/APU silicon revision, power-on RAM fill policy + recorded durable seed, verified board/submapper profile, default peripherals | **Admitted** under claim configuration allowlist (forcing an incompatible board/submapper or modded `nes001_exp_audio_mod` is refused in `Ranked`/`Verify` unless allowlisted). |
| **Machine-altering / hacks** | Sprite-limit removal (`> 8` sprites/line), CPU overclock or extra VBlank scanlines, FDS auto-swap, FDS fast disk load, Game Genie / Pro Action Replay / RAM cheats (`#694`), debugger attach or memory/register write, user `load_state`, rewind, reverse-step, unauthorized run-ahead / speculative drivers | **Refused** under all claims (`Hardcore`, `Ranked`, `Verify`). Authorized private rollback/run-ahead follows [ADR-0005] §10 (Hardcore run-ahead off pending driver qualification; Ranked confirmed rollback only; Verify sealed log only). |

---

### 10. Provisional performance budget (measured baseline recorded; Play-mode optimization tracked in `#1557`)

Following [ADR-0011], [ADR-0013], and [ADR-0027], measure `System<Nes>` via `top-bench` in the workspace release profile (`lto = "fat"`, `codegen-units = 1`), pinned to one host core, using `perf_event_open` user-mode retired host instructions per emulated second (median of 9 warmed runs, normalized against the exact NTSC half-master ratio `472,500,000 / 11 Hz`) alongside wall-clock throughput, with canonical `NESV` v1 video capture and 48 kHz `AUD1` PCM verification enabled.

#### 10.1 Matched synthetic scenes, targets, and measured baseline

Measured across 600 fields after 120 warm-up fields (`428,839,200` half-master ticks = `9.9836` emulated seconds; `9/9` identical `ticks`, `state`, and `sha1` per scene). Because stock `MMC3` carries no expansion audio, `nes-mmc3-a12` exercises `MMC3` `A12`-filtered scanline IRQs with active 2A03 audio, and `nes-mmc3-a12-exp-audio` exercises `VRC7a` (`FamicomRf`) scanline IRQs with active 2A03 audio plus 6-channel OPLL expansion audio and 48 kHz mixing. Target columns remain unchanged; closing the `Play` throughput gap is tracked in `#1557` (`P-NES-PERF`).

| `top-bench` scenario | Workload exercised | `Play` target | `Inspect` trace-only target | `Inspect` armed-miss target | Measured baseline (median of 9, normalized host insns/emu-s) |
| --- | --- | --- | --- | --- | --- |
| `nes-idle-nrom` | NROM-256 idle loop, rendering enabled, quiet APU (scheduler + PPU raster floor) | `>= 20×` real time | `<= 2.5× Play` | `<= 2.2× Play` | `Play` `5,845,836,618` (`> 1×`, `1.61×` wall, below target — `#1557`); trace `5,375,209,692` (`0.919×`, PASS); armed `5,658,877,481` (`0.968×`, PASS) |
| `nes-scroll-sprites-midframe` | Scrolling BG + 64 sprites + sprite-0 hit + two mid-frame `$2006`/`$2005` splits | `>= 15×` real time | `<= 2.5× Play` | `<= 2.2× Play` | `Play` `5,915,733,352` (`> 1×`, `1.47×` wall, below target — `#1557`); trace `5,441,527,217` (`0.920×`, PASS); armed `5,724,470,550` (`0.968×`, PASS) |
| `nes-heavy-oam-dmc-dma` | Per-frame `$4014` OAM DMA overlapping rate-`$F` (54-cyc) DMC DMA + `$4016`/`$4017` polls | `>= 15×` real time | `<= 2.5× Play` | `<= 2.2× Play` | `Play` `5,910,564,172` (`> 1×`, `1.44×` wall, below target — `#1557`); trace `5,431,339,530` (`0.919×`, PASS); armed `5,713,933,880` (`0.967×`, PASS) |
| `nes-mmc3-a12` | `MMC3` `A12`-filtered scanline IRQs + 64 sprites + active 2A03 Pulse 1 / Triangle audio | `>= 12×` real time | `<= 2.5× Play` | `<= 2.2× Play` | `Play` `6,184,914,889` (`> 1×`, `1.39×` wall, below target — `#1557`); trace `5,708,864,143` (`0.923×`, PASS); armed `5,991,812,762` (`0.969×`, PASS) |
| `nes-mmc3-a12-exp-audio` | `VRC7a` (`FamicomRf`) scanline IRQs + active 2A03 + 6-channel OPLL expansion audio + 48 kHz mix | `>= 12×` real time | `<= 2.5× Play` | `<= 2.2× Play` | `Play` `6,737,212,036` (`> 1×`, `1.33×` wall, below target — `#1557`); trace `6,251,303,985` (`0.928×`, PASS); armed `6,536,094,206` (`0.970×`, PASS) |

All five scenes exceed `1×` real time and **pass** both `Inspect` ceilings (`0.919×–0.928×` trace-only `<= 2.5× Play`; `0.967×–0.970×` armed-miss `<= 2.2× Play`). `Inspect` measures below `1.0× Play` because `nes-play` captures full-raster `NESV` v1 video (`FieldWriter::span` + `nesv_digest` + `ZapperBeamTap`) whereas the `Inspect` passes use `DiscardOutput`. The `Play` unbatched per-edge baseline gap is tracked in `#1557` (`P-NES-PERF`).

#### 10.2 `top-bench` CLI invocation and 3-mode budget check rules

Run each scene in release mode on a quiet, CPU-pinned Linux host:

```text
top-bench <scenario> --warmup 120 --fields 600 --json <baseline.json>
top-bench <scenario> --warmup 120 --fields 600 --compare <baseline.json> --threshold 3.0
```

Supported flags for NES scenarios: `--warmup FIELDS` (minimum `6` frames for fixture init sentinel `$00FE == $A5`; `120` recommended for steady-state measurement), `--fields FIELDS`, `--json FILE`, `--compare BASELINE`, `--threshold PERCENT`, and `--wall-only` (when `perf_event_open` is unavailable).

- **3-mode measurement from one warmed checkpoint:** After warm-up, `top-bench` saves a `Slot<NesMachine>` checkpoint and runs all three modes (`nes-play`, `nes-inspect-trace`, `nes-inspect-armed-miss`) plus a 48 kHz `AUD1` replay verification over the exact same tick window, asserting identical final `cut` and `state_hash` across every pass:
  - `nes-play`: `System<Nes>::nes_run_frame_video` (`Play`) capturing full-raster `NESV` v1 via `FieldWriter` + `nesv_digest` while the core executes the Ricoh DAC and 48 kHz resampler on every APU edge. Checks wall-clock throughput against the scene's real-time target (`20×` / `15×` / `12×`).
  - `nes-inspect-trace`: `System<Nes>::run_until` (`Inspect`, `stopping = false`, `TableKind::Exact`) with a single non-generic `Observer` struct. Checks `trace_ips / play_ips <= 2.5×`.
  - `nes-inspect-armed-miss`: `System<Nes>::nes_run_frame_stoppable` (`Inspect`, `stopping = true`, `TableKind::Exact`) with the same non-generic `Observer` struct armed with unreachable PC/write probes (zero hits). Checks `armed_ips / play_ips <= 2.2×`.
  - `AUD1` replay verification: `System<Nes>::nes_run_until_audio` across the identical frame cuts verifies 48 kHz `PcmBatch` delivery and canonical `AUD1` digests (`audio_digest`), with `non-silent=true` asserted on `nes-heavy-oam-dmc-dma`, `nes-mmc3-a12`, and `nes-mmc3-a12-exp-audio`.
- **Gate (`#617`, `F-NES-PERF`, followed up by `#1557` `P-NES-PERF`):** All five self-contained fixtures (`nes-idle-nrom`, `nes-scroll-sprites-midframe`, `nes-heavy-oam-dmc-dma`, `nes-mmc3-a12`, `nes-mmc3-a12-exp-audio`), the 3-mode `top-bench` harness, and `--json`/`--compare` schema wiring (`stages` rows: `nes-play`, `nes-inspect-trace`, `nes-inspect-armed-miss`) are active. Targets are retained verbatim in §10.1; the behaviour-identical `Play`-mode optimization cut is tracked in `#1557`.

---

## Decision-to-issue traceability matrix

| ADR section / Plan r2 scope | Owning issue(s) | Verification gate |
| --- | --- | --- |
| §2, §4, §8 `I-NES-CORE1`: `System<Nes>`, `DomainId::Nes`, `NesTimebase`, rational `top-runtime` pacing, NROM, PPU registers, probe sites, `S-NES-SYS` §6 `$4017` erratum fix | `#531` | Foreign-domain & cross-profile rejection in both orders; codec round-trips; `nestest`, `instr_*`, `cpu_dummy_reads`; witness row 12; non-NES `standalone_ids.rs` / `schemas/*.lock` unchanged |
| §4, §7 `I-NES-DMA1`: shared OAM/DMC DMA arbiter, `$4000–$401F` split decode, controller `/OE`, `SHX`/`SHY`/`SHA`/`TAS` holds (`NESB`) | `#591` | Witness rows 4–7 at `t−1 / t / t+1`; `sprdma_and_dmc_dma`, `dmc_dma_during_read4`, `read_joy3` |
| §6.1 `I-NES-SEAM1`: closed-enum board contract proven with MMC3, MMC5, and FDS stand-ins | `#596` | Full CPU (`$2000–$2002`) & PPU (`observe_ppu_addr` raw `$3000–$3EFF`) observation seam, side-effect-free `peek`, `audio_strobe()` |
| §4, §5.1, §7 `I-NES-PPU1`: PPU rendering, scroll/OAM pipeline, `NESV` v1 evidence encoding, `frame_cut = 1` (`NESP`) | `#604` | Witness rows 1–3 & 12 at `t−1 / t / t+1`; `ppu_vbl_nmi`, `ppu_open_bus`, `ppu_read_buffer`, `oam_stress`, `sprite_hit`/`sprite_overflow`; `VID2` unchanged |
| §4, §5.2, §7 `I-NES-APU1`: APU channels, DMC on arbiter, exact integer DAC & rational 48 kHz mixer (`NESA`, `NESM`) | `#610` | Witness rows 5 & 8 at `t−1 / t / t+1`; `apu_test` 1–8, `dmc_tests`, `AccuracyCoin` APU/DMC, split/restore partial-sample invariance |
| §10 `F-NES-PERF`: provisional performance budget measurement & re-pin before C4 | `#617` | 4 matched synthetic scenes × 3 modes (`Play`, `<= 2.5×` trace-only, `<= 2.2×` armed-miss) in `top-bench` |
| §1.5, §6.2 `I-NES-LOAD1`: D6 staged loader, ADR-0015 A-SG hash correction table, confirmed battery saves, typed Vs./PlayChoice diagnostics | `#624` | Container matrix (`iNES 1.0`, `NES 2.0`, `UNIF`, headerless), `Foreign::OtherSystem("NES")` guard, typed `#315`/`#316` refusals |
| §6.1 `I-NES-BOARD-DISCRETE`: mappers 2, 3, 7, 11, 34, 66, 71 (`NESC`) | `#632` | `Holy Mapperel` v0.02 discrete boards + bus-conflict submapper matrix |
| §6.1 `I-NES-BOARD-MMC1`: mapper 1 and SxROM variants (`NESC`) | `#639` | `Holy Mapperel` v0.02 M1 (`SEROM`/`SNROM`/`SOROM`/`SUROM`/`SXROM`) + consecutive-write filter |
| §4, §6.1 `I-NES-BOARD-MMC3`: mapper 4 per submapper (`MMC3B`/`C`, `MMC3A`/NEC, `MC-ACC`), `MMC6`, mapper 206 (`NESC`) | `#647` | Witness row 9 at `t−1 / t / t+1`; `mmc3_test_2`, `mmc3_irq_tests`, `Holy Mapperel` M4 |
| §6.1 `I-NES-BOARD-LATCH`: `MMC2` and `MMC4` post-fetch tile latches (`NESC`) | `#656` | `Holy Mapperel` v0.02 M9/M10 + exact `$0FD8`/`$0FE8` vs `$1FD8–$1FDF` latch tests |
| §4, §6.1 `I-NES-BOARD-VRC24`: Konami `VRC2` and `VRC4` (`21`, `22`, `23`, `25`, `NESC`) | `#661` | Witness row 10 (VRC4 scanline/cycle IRQ) at `t−1 / t / t+1`; submapper pin-wiring matrix |
| §4, §6.1 `I-NES-BOARD-FME7`: Sunsoft `FME-7` (mapper 69 control/PRG/CHR/WRAM/IRQ only, `NESC`) | `#667` | Witness row 10 (FME-7 `$0000 -> $FFFF` IRQ) at `t−1 / t / t+1`; `Holy Mapperel` M69; silent `expansion_audio == false` gating |
| §7, §9 `F-NES-STATE`: savestates (`Slot`/`Positional`/`File`), rewind, run-ahead, timestamped movies, peer identity, ADR-0005 gate | `#678` | Atomic load rejection, non-NES `schemas/*.lock`/`standalone_ids.rs` invariance, timestamped movie replay, confirmed-only durable writes |
| §5.1 `F-NES-PALETTE`: versioned presentation palette, `.pal` import, NTSC composite filter | `#683` | `NESV` v1 digest invariance across palette/composite/crop presentation changes |
| §1.3, §2.4 `F-NES-DESK`: `"NES / Famicom"` & `"Famicom Disk System"` library entries, desktop integration | `#690` | Shared D6 loader across scan/open/headless; console & region badges |
| §6.2, §9 `F-NES-CHEATS`: Game Genie, PAR, RAM cheats, header-aware `IPS`/`BPS`/`UPS` soft patches | `#694` | Header-aware patch validation (re-entering D6 Stage 1); ADR-0005 claim refusal on active cheats |
| §8 `F-NES-DBG1`: debugger core, `NesSharedObserver`, `StopSite::LineStart` `u16` widening, side-effect-free peeks, CDL/trace/profiler | `#707` | Zero `Play` cost, single `Inspect` instantiation, `CONTRIBUTING.md` budget, `341×262`/`341×312` event viewer |
| §1.2, §2.2, §4 `I-NES-PAL1`: PAL NES (`RP2A07`/`RP2C07`) and Dendy (`UA6527P`/`UA6538`) profiles | `#734` | PAL `SYNC`-gated DMA, `RP2C07` lines 265–310 forced refresh, PAL/Dendy emphasis swap & 48 kHz ratio |
| §3, §5.2, §6.1 `I-NES-EXPMIX` & C9 expansion-audio boards (`VRC6`, `VRC7`, `N163`, `5B`, `MMC5`; `NEXP`, `NVRC`) | `#749`, `#757`, `#768`, `#775`, `#792`, `#799` | Per-console expansion routing, versioned mixer, witness row 11 (`VRC7` NTSC & PAL/Dendy rational clock), `arch_lint.py` clean |
| §1.4 Famicom Disk System spec (`S-NES-FDS`) & drive/RAM adapter/audio/delta saves (`I-NES-FDS1`, `NFDS`) | `#853`, `#855` | Mandatory `Slot::FdsBios` hash check, `.fds`/`.qd` bad-CRC preservation, old-state detach/replace, auto-swap off |
| §1.5 Deferred arcade hardware (Vs. System & PlayChoice-10) | `#315`, `#316` | Typed `UnsupportedConsole::{VsSystem, PlayChoice10}` refusal |

---

## Consequences

- **Exact, drift-free timing on every regional profile:** The profile-local half-master grid places NTSC (`15/24`), PAL (`19/32`), and Dendy (`15+15`) CPU, `M2`, and PPU dot edges on integer ticks with zero off-grid edges, while rational `top-runtime` pacing and rational VRC7 step accumulation avoid LCM horizon collapse and floating-point drift.
- **Zero disruption to existing families:** `VID2` bytes, `DomainId` tags `0..=9`, `top-6502` NMOS profiles, `schemas/*.lock`, `standalone_ids.rs`, and MD scheduler instantiation counts remain untouched.
- **Clean-room modularity:** Closed-enum board dispatch and sibling expansion-audio units satisfy `tools/arch_lint.py` and keep `MMC3`, `MMC5`, and `FDS` support first-class without per-access dynamic dispatch.
- **Explicit trade-off:** Provisional choices backed by Mesen2 (`b9fa69dd`) remain bound to `behaviour_epoch = 1`; settling high-impact unknowns via hardware logic-analyzer captures will bump `behaviour_epoch` and refresh goldens cleanly under [ADR-0003].

---

## Alternatives rejected

- **Hardcoding a fixed numeric tag (such as `10`) for `DomainId::Nes` in this ADR:** Risks wire-tag collision with parallel epics (notably [ADR-0028] reserving `10`/`11` for SNES). Claiming the next free tag at `#531` merge time eliminates coordination races.
- **Whole-master-clock grid (`1 × f_master`) instead of half-master (`2 × f_master`):** Fails to place Dendy's odd `÷15` φ1/φ2 half-cycle (`7.5` master clocks) and `RP2A07`'s `19/32` `M2` rising edge (`6.5` master clocks) on integer ticks.
- **Common LCM tick grid for PAL/Dendy + VRC7 resonator:** Produces an exact `27,931,798,125,000 Hz` (`≈ 27.932 THz`) tick rate, shrinking the `u64` horizon to `≈ 7.64` days for an audio-only write-only chip. Exact rational phase accumulation in `NVRC` gives zero drift at negligible cost.
- **Amending `VID2` wire bytes in place for NES phase/backdrop metadata:** Would risk breaking existing family `VID2` digests or bloating non-NES spans. A dedicated versioned `NESV` v1 evidence stream leaves `VID2` untouched for all existing families.
- **Blargg's 203-entry 1D TND lookup table (`max_err ≈ 424.9 LSB`):** Unnecessary when the exact `u64` rational formula has zero table overhead, zero floats, and `max_err = 0.499951 LSB <= 0.5 LSB`.
- **Clocking movies on guest `$4016` strobes or sniffing filenames for region/console:** Breaks DPCM-corrupted polling, lag-frame determinism, and content-addressed machine identity.
- **HLE FDS BIOS or silent NROM fallback for unknown mappers / Vs. / PlayChoice-10:** Violates clean-room accuracy and ADR-0005 integrity; typed diagnostics and verified BIOS hashes keep every launch auditable.

---

## Open questions and unknown references (35 unknowns)

Open unknowns record hardware questions awaiting silicon or logic-analyzer confirmation and **do not block Stage-2 implementation**: the Stage-1 `//!` specs and `tie_rev = 1` define the deterministic provisional baseline until hardware evidence supersedes them.

| Range | Subsystem | Linked unknown files (all 35 entries) |
| --- | --- | --- |
| `U-1100`–`U-1105` | System, `M2`, DMA & power (`S-NES-SYS`) | [U-1100], [U-1101], [U-1102], [U-1103], [U-1104], [U-1105] |
| `U-1110`–`U-1117` | PPU (`S-NES-PPU`) | [U-1110], [U-1111], [U-1112], [U-1113], [U-1114], [U-1115], [U-1116], [U-1117] |
| `U-1130`–`U-1136` | APU & analog audio (`S-NES-APU`) | [U-1130], [U-1131], [U-1132], [U-1133], [U-1134], [U-1135], [U-1136] |
| `U-1140`–`U-1147` | Cartridge boards & power-on (`S-NES-BOARD`) | [U-1140], [U-1141], [U-1142], [U-1143], [U-1144], [U-1145], [U-1146], [U-1147] |
| `U-1400`–`U-1405` | Shared NMOS 6502 / Ricoh (`top-6502`) | [U-1400], [U-1401], [U-1402], [U-1403], [U-1404], [U-1405] |

---

## Review at acceptance (2026-12-24)

Accepted as implemented. The gate issue #516, the epic #353 and all 27
implementation issues are closed. The numbers and names this record
reserves were compared with `main` at `c7d4a85c1`. The design was not read
again line by line. The notes say where the text and the code differ
today; in each of them the code and the lock file are the later word, and
none changes the decision.

1. The numbers are final: `DomainId::Nes = 12`, `SourceId::NesPpu = 12` and
   `NesApu = 13` (the text does not name the second), `GuestCpu::Rp2a03 = 8`
   and `Rp2a07 = 9`.
2. The chunks `NEXP` and `NFDS` were never created. The state of the
   expansion sound and of the disk system is saved in `NESC`. `NESK`, the
   Family BASIC keyboard, exists and is not in the text. The behaviour epoch
   is 19; `schemas/nes.lock` is the authority for chunk versions.
3. There is no `top-audio::nes`. The mixer and the resampler are in
   `top-apu`.
4. VRC6, Namco 163, MMC5 and disk system sound are in
   `crates/top-cart/src/nes/`. VRC7 and Sunsoft 5B sound, the processor glue,
   the console profiles, the controllers, NSF and Game Genie are in
   `top-nes`.
5. The performance budget of §10 is not met. It stays open in #1557. The Vs.
   System (#315) and PlayChoice-10 (#316) stay deferred.
6. The matrix row for #617 says four matched scenes and §10.1 lists five. The
   two were not reconciled here.

[ADR-0002]: 0002-timebase-and-scheduling.md
[ADR-0003]: 0003-state-model.md
[ADR-0004]: 0004-cpu-core-form.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0006]: 0006-frontend-core-contract-and-video-backends.md
[ADR-0011]: 0011-sh2-performance-baseline.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[ADR-0015]: 0015-sms-gg-family.md
[ADR-0016]: 0016-neo-geo-cd-family.md
[ADR-0025]: 0025-game-boy-family.md
[ADR-0027]: 0027-atari-lynx-family.md
[ADR-0028]: 0028-snes-family.md
[clean-room policy]: ../process/CLEAN-ROOM.md
[hacks]: ../process/HACKS.md
[hack-registry]: ../hacks/REGISTRY.toml
[unknowns]: ../unknowns/INDEX.md
[nes-manifest]: ../../corpus/testroms/nes.sha256
[contributing]: ../../CONTRIBUTING.md
[arch-lint]: ../../tools/arch_lint.py
[schema-lock]: ../../schemas/
[standalone-ids]: ../../crates/top-core/tests/standalone_ids.rs
[6502 / Ricoh CPU spec]: ../../crates/top-6502/src/lib.rs
[frozen CPU bus contract]: ../../crates/top-6502/src/bus.rs
[6502-bus]: ../../crates/top-6502/src/bus.rs
[PPU spec (`S-NES-PPU`, `#499`)]: ../../crates/top-ppu/src/lib.rs
[APU spec (`S-NES-APU`, `#504`)]: ../../crates/top-apu/src/lib.rs
[System & DMA spec (`S-NES-SYS`, `#508`)]: ../../crates/top-core/src/nes/mod.rs
[Cartridge & tier-1 boards spec (`S-NES-BOARD`, `#513`)]: ../../crates/top-cart/src/nes/mod.rs
[S-NES-BOARD]: ../../crates/top-cart/src/nes/mod.rs
[ym2413]: ../../crates/top-ym2413/src/lib.rs
[ym2413-bus]: ../../crates/top-ym2413/src/bus.rs
[Composition]: ../../crates/top-core/src/exec.rs
[top-time]: ../../crates/top-time/src/lib.rs
[observe]: ../../crates/top-bus/src/observe.rs
[av-rs]: ../../crates/top-bus/src/av.rs
[guest-rs]: ../../crates/top-bus/src/guest.rs
[snapshot]: ../../crates/top-state/src/snapshot.rs
[codec]: ../../crates/top-state/src/codec.rs
[host-observe]: ../../crates/top-host-api/src/observe.rs
[identify]: ../../crates/top-cart/src/identify.rs
[content-id]: ../../crates/top-content/src/identify.rs
[content-arch]: ../../crates/top-content/src/archive.rs
[firmware]: ../../crates/top-content/src/firmware.rs
[shared-observer]: ../../crates/top-session/src/debug/access_observer.rs
[runtime-content]: ../../crates/top-runtime/src/content.rs
[runtime-session]: ../../crates/top-runtime/src/session.rs
[pacing]: ../../crates/top-runtime/src/pacing.rs
[ui-systems]: ../../crates/top-ui/src/game_list/systems.rs
[app-libview]: ../../apps/top-app/src/desktop/library_view.rs
[libretro-ffi]: ../../crates/top-libretro/src/ffi.rs
[U-1100]: ../unknowns/U-1100-nes-m2-and-bus-edge-phases.md
[U-1101]: ../unknowns/U-1101-nes-pal-dma-io-fetches.md
[U-1102]: ../unknowns/U-1102-nes-dendy-dma-variants.md
[U-1103]: ../unknowns/U-1103-nes-dendy-board-wiring.md
[U-1104]: ../unknowns/U-1104-nes-cpu-open-bus-decay.md
[U-1105]: ../unknowns/U-1105-nes-power-reset-phase-offsets.md
[U-1110]: ../unknowns/U-1110-nes-ppu-warmup-phase.md
[U-1111]: ../unknowns/U-1111-nes-ppu-nmi-regional-races.md
[U-1112]: ../unknowns/U-1112-nes-ppu-latch-oam-retention.md
[U-1113]: ../unknowns/U-1113-nes-ppu-ppudata-collisions.md
[U-1114]: ../unknowns/U-1114-nes-ppu-scroll-transfer-collisions.md
[U-1115]: ../unknowns/U-1115-nes-ppu-cartridge-bus-phases.md
[U-1116]: ../unknowns/U-1116-nes-ppu-oam-row-transitions.md
[U-1117]: ../unknowns/U-1117-nes-ppu-dendy-composite-gates.md
[U-1130]: ../unknowns/U-1130-nes-apu-analog-filters-and-board-dac-curves.md
[U-1131]: ../unknowns/U-1131-nes-apu-power-on-and-soft-reset-state.md
[U-1132]: ../unknowns/U-1132-nes-apu-dmc-1byte-duplication-and-pal-dma-revisions.md
[U-1133]: ../unknowns/U-1133-nes-apu-4011-write-collision-and-test-registers.md
[U-1134]: ../unknowns/U-1134-nes-apu-pal-frame-counter-5step-and-irq-edge.md
[U-1135]: ../unknowns/U-1135-nes-apu-early-rev0-and-dendy-clone-variants.md
[U-1136]: ../unknowns/U-1136-nes-apu-length-counter-and-sweep-corner-races.md
[U-1140]: ../unknowns/U-1140-nes-mmc1-consecutive-write-reset-and-surom-chr-a16.md
[U-1141]: ../unknowns/U-1141-nes-mmc3-a12-filter-and-c001-double-write-revisions.md
[U-1142]: ../unknowns/U-1142-nes-mmc6-disabled-half-readback-and-a001-gating.md
[U-1143]: ../unknowns/U-1143-nes-discrete-bus-conflicts-default-and-analog-dominance.md
[U-1144]: ../unknowns/U-1144-nes-vrc2-vrc4-wram-enable-microwire-and-poweron.md
[U-1145]: ../unknowns/U-1145-nes-bf9097-mirroring-polarity-and-decode-range.md
[U-1146]: ../unknowns/U-1146-nes-dxrom-namco108-decode-mask-and-poweron.md
[U-1147]: ../unknowns/U-1147-nes-board-poweron-ram-and-latch-undefined-state.md
[U-1400]: ../unknowns/U-1400-nmos-immediate-masks.md
[U-1401]: ../unknowns/U-1401-6507-indexed-stores.md
[U-1402]: ../unknowns/U-1402-ricoh-store-corruption.md
[U-1403]: ../unknowns/U-1403-nmos-held-reads.md
[U-1404]: ../unknowns/U-1404-nmos-reset-bus.md
[U-1405]: ../unknowns/U-1405-nmos-so-sampling.md
