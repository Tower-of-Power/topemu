<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0027 — Atari Lynx family

- Status: Accepted as implemented, 2026-12-24, by the architecture guardian under the owner's delegation. See "Review at acceptance" below.
- Date: 2026-12-20
- Scope: **M-LYNX** epic ([#370]), covering Atari Lynx I and Atari Lynx II ("Hayato") as a native TopEmu system family (`System<Lynx>` and `System<LynxLink>`), shared crate contracts, and implementation gates (`#389`..`#455`, `#727`).
- Basis: [M-LYNX plan r2] D1–D17, [ADR-0002], [ADR-0003], [ADR-0004], [ADR-0005], [ADR-0006], [ADR-0013], [ADR-0015] (`System<GgPair>` link precedent), [ADR-0016] (single-domain local `Timebase` precedent), [ADR-0019], [ADR-0020], [ADR-0021], and [ADR-0025].
- Stage-1 behavioural specs (hardware authority for the Stage-2 implementation, written under the [clean-room policy]):
  - [65SC02 CPU spec] (`crates/top-6502/src/lib.rs`, `### 65SC02 variant (M-LYNX)`)
  - [Mikey spec] (`crates/top-mikey/src/lib.rs`)
  - [Suzy spec] (`crates/top-suzy/src/lib.rs`)
  - [Cartridge hardware spec] (`crates/top-cart/src/lynx/cart.rs`)
  - [Board I/O spec] (`crates/top-core/src/lynx/mod.rs`)
  - [Media & catalogue spec] (`crates/top-cart/src/lynx/mod.rs`, [catalogue.tsv])

## Context

The Atari Lynx pairs a 65SC02-family CPU integrated inside **Mikey** with a bus-mastering sprite blitter and math coprocessor (**Suzy**), sharing 64 KiB of DRAM on a single `16,000,000 Hz` crystal (`62.5 ns` per master tick). Unlike fixed-rate TV consoles, Mikey's programmable timers (`TIM0BKUP`, `TIM2BKUP`) drive LCD line and frame cadence dynamically (typically 50, 60, or 75 Hz), its palette can be rewritten mid-line between 12-tick pixel transfers, Suzy halts the CPU via a four-gate handshake (`SPRGO`, `SUZYBUSEN`, `CPUSLEEP`, `SDONEACK`) while yielding to 28-tick LCD DMA bursts and enabled Mikey IRQs, cartridges stream through a shift register (`74HC164`) and 11-bit ripple counter (`74HC4040`) with optional `AUDIN` banking and Microwire `93Cxx` EEPROMs, and **ComLynx** links 2–8 consoles over a single open-collector wired-AND line.

This ADR turns the five merged Stage-1 `//!` hardware specifications and the [U-2200..U-2269][unknowns] registry into an implementable, deterministic contract. Hardware facts, register maps, and confidence tags stay in the source headers; Stage-2 implementers work from those headers, this ADR, and tests, and copy no external emulator source code.

---

## 1. Composition, `DomainId::Lynx`, local `Timebase`, and exact rational 48 kHz audio

### 1.1 Machine composition and crate ownership

Construct standalone `System<Lynx>` in `top_core::lynx` using a static [`Composition`][Composition] with the 65SC02 master at rank 0 and identical Fast and Exact tie ordering initially. Construct linked ComLynx `System<LynxLink>` in `top_core::lynx::link` (§7).

| Crate / module | Ownership and boundary (`#![no_std]`, `#![forbid(unsafe_code)]`, `#![deny(clippy::float_arithmetic)]` on chip/core crates) |
| --- | --- |
| `top-6502` | Shared CMOS CPU profiles `M65sc02` (Lynx I) and `M65sc02BitOps` (Lynx II) on the frozen bus interface (§2). Vector ingestion stays in `top-vectors`. |
| `top-mikey` | Timers 0–7, 1024-tick shared prescaler and 16-tick arbitration ring, interrupt controller (`INTRST`/`INTSET`), LCD DMA and palette, 4 LFSR audio channels + Lynx II stereo mixer, ComLynx UART, `IODIR`/`IODAT`, `SYSCTL1`, `CPUSLEEP`/`SDONEACK`. |
| `top-suzy` | Sprite blitter FSM with exact bus/internal cost model, collision and depository/EVERON, math unit (`SIGN`/`ACCUMULATE`/divide/`UNSAFE`), joystick/switches and `RCART0`/`RCART1` strobes. |
| `top_cart::lynx::cart` | Sequential cartridge bus (`74HC164` shifter, `74HC4040` ripple counter, `/CART0`, `/CART1`), per-cartridge `AUDIN` routing, Bank-1 NVRAM / `LNX2` RAM, and `93C46`–`93C86` Microwire EEPROMs. |
| `top_core::lynx` | Board decode (`$FFF9` `MAPCTL`, `$FFF8` DRAM, 64 KiB DRAM, boot ROM overlay), bus arbitration, deterministic power-on seeding, `System<Lynx>`, `System<LynxLink>`, and `run_lynx_stoppable`. |
| `top_cart::lynx` | Single pure media parser (`.lnx`, `LNX2`, `.lyx`, BLL `.o`), SHA-1 fact table ([catalogue.tsv]), ambiguity reporting, override resolution, and `.e2p`/NVRAM geometry validation (§10). |
| `top_lynx::audio` | Deterministic integer 48 kHz rational mixer and resampler (mixer revision 1; §1.5). |
| `top_session::lynx` | `LynxSession` and `LynxLinkSession`, pacing, confirmed save persistence, movies, cheats, claims gate, presentation (DAC, fixed-point ghosting, rotation/follow-flip), and `LynxSharedObserver`. |

Declare `layer = "chip"` under `[package.metadata.top-arch]` in the `top-mikey` and `top-suzy` manifests. Neither `top-mikey` nor `top-suzy` may depend on `top-core`, `top-cart`, `top-content`, `top-session`, or host I/O.

Freeze the two retail board profiles under `LynxModel`:

| `LynxModel` | Discriminant | CPU profile | `MIKEYHREV` / `SUZYHREV` | `MAPCTL` readback | Audio (`$FD40–$FD50`) | Forced-low `REST` |
| --- | ---: | --- | --- | --- | --- | --- |
| `LynxI` | `0` | `M65sc02` (no Rockwell bit ops) | `$01` / `$01` | Written value verbatim | Unmapped (`$FD` read, writes ignored); mono sum | Blanks frame |
| `LynxII` (default) | `1` | `M65sc02BitOps` (Rockwell `RMB`/`SMB`/`BBR`/`BBS`) | `$02` / `$01` | `(val \| $70) ^ $80` | `ATTEN_A–D`, `MPAN`, `MSTEREO`; stereo | Normal display |

Ordinary launches default to `LynxII` (matching the pinned reference default and `LNX2` compatibility); users and tests select `LynxI` or `LynxII` explicitly, and `LNX2` `$3B` bit 0 requests `LynxII`. Both models share the exact `16,000,000 Hz` crystal and programmable LCD timing.

### 1.2 `DomainId::Lynx` and PLUMB allocations (`#389`)

Add append-only `DomainId::Lynx` to [`crates/top-time/src/lib.rs`][top-time], where **1 tick = 1 master crystal cycle (`1 / 16,000,000 s` = `62.5 ns`)**. On the current `origin/main` base (`NgMvs = 5`, `NgAes = 6`, `Gb = 7`), the next free wire tag is `8`. `I-LYNX-PLUMB` (`#389`) **claims the actual next free discriminant at merge time** (`8` unless another family claims it first) and freezes it permanently across all codecs.

| Shared boundary | `I-LYNX-PLUMB` (`#389`) contract |
| --- | --- |
| `top-time` | Append `DomainId::Lynx`, `Time::lynx(edge: u64)`, and `LynxTimebase`. |
| `top-bus::observe` | Append `DomainId::Lynx` to [`domain_from_u8`][observe] (`domain_tag` already casts `domain as u8`); reject unknown tags before mutation. |
| `top-state::snapshot` & `codec` | Accept `DomainId::Lynx` in [`get_cut`][snapshot] (1-byte tag + big-endian `u64` edge) and `Pod for DomainId`; keep tags `0..=7` unchanged; validate composition compatibility before commit. |
| `top-bus::av::SourceId` | Append `SourceId::LynxLcd` (next free tag after `GbPpu = 7` and `GbApu = 8`; `9` on current `origin/main`, or next free at merge). |
| `top-bus::SourceId` | Keep existing `Master`, `Device(TargetId)`, `Stage`, `Host`; assign stable Lynx `TargetId`s for Mikey, Suzy, and Cartridge. |
| `top_bus::guest::GuestCpu` | Append `GuestCpu::M65SC02` (`"65SC02"`). |
| `top-cart::Family` | Append `Family::Lynx` (label `"Atari Lynx"`, `frame_cut() = 1`); register extensions `lnx`, `lyx`, and `o` (`.o` accepted **only** with valid `[$80, $08]` + `"BS93"` header). `top-content` re-exports them. |
| `top-host-api` | Expose Option 1, Option 2, and Pause inputs; `top-libretro` declines Lynx without advertising its extensions until `#449`/`#275`. |
| `top-content::firmware::Slot` | Add `Slot::LynxBoot` (key `"lynx-boot"`, exact length 512 bytes; §9). |
| Exhaustive matches | Update all cross-crate matches with typed `Unsupported` errors (never `panic!`/`todo!`) until behaviour cuts land. Preserve every non-Lynx family's `schemas/*.lock` and `standalone_ids.rs` rows byte-for-byte. |

### 1.3 Local `LynxTimebase` per ADR-0016 (`#389`, `#393`)

Implement single-domain `LynxTimebase` in [`crates/top-time/src/lib.rs`][top-time] following [ADR-0016]:

```text
TICKS_PER_SECOND = 16_000_000     (1 tick = 62.5 ns)
MASTER           = 1
CPU_PAGE         = 4              (4 MHz page-mode fetch)
CPU_NORMAL       = 5              (3.2 MHz normal / register cycle)
PIXEL            = 12             (160 px -> 1,920 active ticks/line)
DMA_BURST        = 28             (8-byte LCD DMA burst)
DMA_CADENCE      = 192            (10 bursts/line)
REFRESH          = 256            (4-tick standalone DRAM refresh)
STD_LINE_60HZ    = 2_544          (T0 = 158 @ 1 us -> 159 us)
STD_FRAME_60HZ   = 267_120        (T2 = 104 -> 105 lines, 59.898 Hz)
```

- `LynxTimebase::is_live(t)` returns `true` iff `t.domain == DomainId::Lynx`.
- `DomainTimebase`, `NgcdTimebase`, `NgpTimebase`, `NeoGeoTimebase`, and any sibling standalone `Timebase` **must reject** `DomainId::Lynx`.
- `LynxTimebase::cmp(a, b)`, `align_up`, `align_after`, and `to_ref_floor` **must validate every operand's domain before any equality or same-tag fast path** — including `cmp(foreign, foreign)` at equal numeric edges. Comparing `Lynx` against any foreign domain is a checked programming error (panics in **both** argument orders inside `Timebase`, and is rejected with a typed error at every external/session/state boundary before calling `Timebase`).
- `Composition::reference_bounds` for `Lynx` and `LynxLink` accepts ordered `DomainId::Lynx` endpoints (`from.edge <= target.edge`) and rejects foreign domains or reversed bounds before any mutation. `u64::MAX` is reserved as the terminal exclusive horizon; internal alignments saturate at `u64::MAX`.

**Named tests (`#389`):**
- `lynx_timebase_rejects_foreign_in_both_orders`: verifies `LynxTimebase::cmp(lynx, md)`, `cmp(md, lynx)`, `cmp(md, md)` (equal edges), `align_up`/`align_after` with foreign clock or `at`, and `DomainTimebase::cmp(md, lynx)` / `cmp(lynx, md)` all panic; and `Composition::reference_bounds` returns `None` for foreign or reversed endpoints without mutating state.
- `lynx_domain_codec_roundtrip_and_reject`: round-trips `DomainId::Lynx` through `top-bus::observe::domain_from_u8`, `top-state::snapshot::{put_cut,get_cut}`, and `top-state::codec`, and rejects unknown tags (`255`, next unused tag) cleanly.

### 1.4 Reference limits (`#393`, `#394`, `#400`, `#405`)

- **Frame horizon cap (`FIELD_MAX`):** `400,000` master ticks (`25.0 ms`, `40.0 Hz` floor). This strictly covers standard 75 Hz (`213,360`), 60 Hz (`267,120`), 50 Hz (`319,200`), and extended-VBlank 50 Hz modes up to 131 lines (`398,240`) while bounding per-frame video/audio staging and preventing hangs when Timers 0/2 are stopped or configured with huge backups (§5).
- **Audio sample bound per frame:** At most `ceil(400_000 * 3 / 1_000) + 1 = 1,201` stereo pairs per logical frame (preallocate `1,202` pairs in `LynxSession` and per seat in `LynxLinkSession`), comfortably inside `top-runtime`'s `60 ms` target / `120 ms` capacity (`5,760` pairs) ring buffer.
- **Video arena bound per frame:** Preallocate at least `256` `SourceLine`s, `512` `SourceSpan`s, and `32,768` `PixelCode`s (`> 204` full 160-pixel lines, covering all standard and extended visible frames plus split opening/closing fragments). If a pathological guest drives `TIM0BKUP = 0` with `TIM2` stopped for `400,000` ticks and exhausts the preallocated arena, `FieldWriter` cleanly sets `FieldInfo::complete = false` without panicking or corrupting emulation (ADR-0005 §3).
- **Arbitrary `run_until` horizon:** Any ordered `u64` horizon up to `u64::MAX` using checked `u64`/`u128` arithmetic (zero silent overflow).

### 1.5 Exact rational 48 kHz audio (`#400`)

The canonical output sample rate is `48,000 Hz`, giving the exact reduced ratio:

$$\frac{48{,}000}{16{,}000{,}000} = \frac{3}{1{,}000}\;\text{stereo pairs per master tick} \quad\Longleftrightarrow\quad \frac{1{,}000}{3}\;\text{ticks per stereo pair}$$

- **Fixed power-on grid:** Anchor sample index `0` at cold boot (`t = 0`). The closing edge of zero-based stereo pair `i` (closing boundary `n = i + 1`) is `B(n) = floor(u128(n) * 1_000 / 3)`, matching [`top_audio::grid_tick(n, 16_000_000)`][grid_tick]: `B(0) = 0`, `B(1) = 333`, `B(2) = 666`, `B(3) = 1_000`, `B(4) = 1_333`, repeating widths `W(i) = B(i + 1) - B(i)` of `333, 333, 334` ticks (`1,000` ticks = exact `3` samples, zero long-term drift).
- **Exact rational phase and partial sample in state (`LMXR` chunk):** Persist:
  - `index: u64` — next zero-based stereo sample to emit (`n = index + 1`).
  - `at: u64` — exact tick up to which the current sample is integrated (`B(index) <= at <= B(index + 1)`).
  - `phase_rem: u16` — exact rational remainder `((index + 1) * 1_000) % 3` in `{0, 1, 2}` (advancing `n -> n + 1` adds `(phase_rem + 1_000) / 3` ticks and updates `phase_rem = (phase_rem + 1_000) % 3`; validated against `u128` formula on load).
  - `partial_area: [i64; 2]` — exact time-weighted integer stereo area accumulated over `[B(index), at)`.
  - `stems: [i8; 4]`, active ultrasonic mute mask (`< 32`-tick borrow period muted while `COUNT_EN = 1`, direct DAC `COUNT_EN = 0` always active; [Mikey spec] §5.3), and Lynx II stereo weights (`MSTEREO`/`MPAN`/`ATTEN_A–D`).
- **Integer stereo mix & gain parity (mixer revision 1, recorded in machine identity):**
  - On **Lynx II**, each unmuted channel `c ∈ 0..4` and ear has weight `w ∈ 0..=15` (`0` if `MSTEREO` disables that ear, `atten` if `MPAN` bit is `1`, `15` if `MPAN` bit is `0`). Instantaneous integer ear level is `4 * sum_c(i64::from(stem[c]) * i64::from(w_ear[c])) ∈ [-30_720, +30_480]`, fitting cleanly in `i16` with zero clipping.
  - On **Lynx I**, every unmuted channel uses `w = 15` on both ears (identical mono gain parity with Lynx II full scale).
  - Over any constant-stem sub-interval `[t0, t1)`, add `(t1 - t0) * level_ear` to `partial_area[ear]`. At closure `t == B(i + 1)`, emit `(partial_area[ear] / i64::from(W(i))).clamp(-32_768, 32_767) as i16` and reset `partial_area = [0, 0]`.
  - No floating-point arithmetic and no host-rate dependency enter `top-core` or `top-audio`. Analog board LPF modelling (`U-2217`) is absent in mixer v1; adding a measured filter later increments `mixer_rev`.
- **Exclusive boundary rule:** A sample closing at `B(i + 1) < T` is emitted during `[from, T)`; a sample with `B(i + 1) == T` stays **pending** for the next run so splitting or restoring at any tick produces bit-identical indexed `PcmBatch` output.

**Named tests (`#400`):**
- `lynx_audio_exact_rational_48khz_long_run`: verifies `16,000,000` ticks emit exactly `48,000` samples with `phase_rem == 0`, zero drift, and exact `W(i) ∈ {333, 333, 334}`.
- `lynx_audio_split_restore_partial_sample_invariance`: splits and restores mid-sample (`at` between `B(i)` and `B(i + 1)`) and exactly at `B(i + 1)`, asserting identical `AUD1` digests and `LMXR` state against a straight run.
- `lynx_audio_lfsr_integrate_dac_and_stereo_matrix`: verifies all 9 feedback taps, XNOR `taps == 0`, direct `-$80` clamp to `+$7F`, saturating integrate mode, direct `AUDcOUTVAL`, `< 32`-tick ultrasonic mute, odd-ring link `Aud3 -> T1`, and Lynx I mono vs Lynx II `MSTEREO`/`MPAN`/`ATTEN_A–D`.

---

## 2. CPU-on-board contract (`top-6502`)

### 2.1 Per-board CPU profiles (`#391`)

Add two monomorphized CMOS profiles to [`crates/top-6502/src/lib.rs`][65SC02 CPU spec] implementing `Profile` (zero dynamic dispatch per opcode; profile discriminant persisted and validated on state load):

| Profile type | Board model | Low nibbles `$x7`, `$xF` | `$CB`, `$DB` | Hold eligibility | IRQ / NMI / SO |
| --- | --- | --- | --- | --- | --- |
| `M65sc02` | `LynxI` | 1-byte / 1-cycle reserved NOPs (`F`, suppress IRQ entry) | 1-byte / 1-cycle reserved NOPs (`F`, suppress IRQ entry) | All cycles (reads and writes) | `/IRQ` and `/RES` only; NMI/SO inactive |
| `M65sc02BitOps` | `LynxII` | Rockwell `RMB0–7`/`SMB0–7` (2 B, 5 cyc ZP RMW) and `BBR0–7`/`BBS0–7` (3 B, 5/6/7 cyc) | 1-byte / 1-cycle reserved NOPs (`F`, suppress IRQ entry) | All cycles (reads and writes) | `/IRQ` and `/RES` only; NMI/SO inactive |

- **Shared CMOS semantics:** Full 16-bit logical and pin address (`pin_address == logical_address`), `pin_sync = None` (logical `SYNC` retained internally for page-mode tracking and debugger), CMOS decimal mode (+1 cycle on `ADC`/`SBC` when `D = 1`, N/Z from adjusted result, `D` cleared on IRQ/BRK/RESET), single-write CMOS RMW (`R(E), D(E), W(E, new)`), 6-cycle `JMP ($xxxx)` / `JMP (abs,X)`, 8-cycle `$5C` NOP, fixed indexed read/shift cycle counts per [65SC02 CPU spec] §1.6, and absent `WAI`/`STP` (`$CB`/`$DB` never halt).
- **Hardware probe (`cpu.lnx` test 7):** At zero-page `$EA`, `$07` on `$FF`, `$87` on `$00`, `$0F` with `$FE`, `$8F` with `$01` yields `FF 00 02 02` on `M65sc02` (Lynx I) and `FE 01 01 01` on `M65sc02BitOps` (Lynx II).
- **SingleStepTests harness (`#391`):** `top-vectors` runs `wdc65c02/v1` pinned in `corpus/singlestep/m65sc02.sha256` (256 files; empty `cb.json`/`db.json` = 0 cases, covered by dedicated Lynx tests) against `corpus/singlestep/m65sc02.exceptions.tsv` with exact per-file hit counts from [65SC02 CPU spec] §1.6. Existing NMOS profiles (`M6502`, `M6507`, `Rp2a03`, `Rp2a07`) remain completely unchanged.

### 2.2 Board bus protocol on the frozen interface (`#391`, `#393`)

`System<Lynx>` drives `top-6502` exclusively through [`crates/top-6502/src/bus.rs`][6502-bus] (`Proposal`, `hold`, `grant`, `reissue`, `sample`, `effect`, `complete`):

1. **Cycle kind before access:** Every pending cycle exposes `Proposal { id, logical_address, pin_address, direction, kind, logical_sync, pin_sync: None, hold_eligible: true }` before arbitration. Both reads and writes are hold-eligible on Lynx.
2. **Board hold (`Cpu::hold`):** Whenever LCD DMA, standalone DRAM refresh, or `CPUSLEEP` / Suzy bus ownership occupies the bus at a CPU cycle boundary, the board withholds grant via `Cpu::hold(id, lines)`. Zero CPU cycles are charged, `Proposal.id` and phase are preserved, and board time advances until the bus is free.
3. **Variable tick cost at grant `g` (`Cpu::grant`):** From `Proposal.kind`, `logical_address`, `MAPCTL`, DRAM row-open state, and Mikey's 10-bit shared prescaler phase, the board computes total cycle cost `c` in 16 MHz ticks:
   - **DRAM / boot ROM fetch (page mode = `4` ticks):** ONLY when sequential mode is enabled (`MAPCTL.7 == 0` and after the first write to `MAPCTL`, per provisional `U-2207`), `kind` is `AccessKind::Opcode` or `AccessKind::Operand`, the fetch stream and physical DRAM row are open, AND `(logical_address & $000F) != 0`.
   - **DRAM / boot ROM normal (`5` ticks):** First fetch, every `$xxx0` 16-byte boundary fetch (which opens the DRAM row for `$xxx1–$xxxF`), taken relative branch to a different address, any `DataRead`/`DataWrite`/`StackPush`/`StackPull`/`Vector`/`DiscardedOpcode`/`DummyRead` (data/stack/vector/RMW close the row; branch/implied dummies preserve stream state per [65SC02 CPU spec] §1.5; direct absolute `JMP` provisionally keeps stream open per `U-2207`), and the first fetch after any LCD DMA burst or DRAM refresh invalidates the physical DRAM row.
   - **Mikey timer/audio registers (`$FD00–$FD3F`, slots `0..=11`, when `MAPCTL.1 == 0`):** `5 + ((slot - (prescaler_phase & $0F)) & $0F)` ticks (`5..=20` ticks; closes DRAM row).
   - **Other Mikey registers (`$FD40–$FDFF`) and `$FFF9` (`MAPCTL`):** `5` ticks (0 extra arbitration ticks; closes DRAM row).
   - **Suzy reads (`$FC00–$FCFF` except `RCART0`/`RCART1`, when `MAPCTL.0 == 0`):** `5 + 3 = 8` ticks (`U-2249`/`U-2251`; closes DRAM row).
   - **Suzy `RCART0`/`RCART1` (`$FCB2–$FCB3`) reads:** `5 + 3 + 7 = 15` ticks (`U-2251`; closes DRAM row).
   - **Suzy writes (including `RCART0`/`RCART1`):** `5` ticks (`U-2249`/`U-2251`; closes DRAM row).
4. **Effect, sample, and completion placement:** For grant at `g` with cost `c`, install `Timing::timed(e, s, end)` with `e = g + c - 1`, `s = e`, and `end = g + c`. Mikey advances through `e` (consuming any timer arbitration wait `w = (slot - phase) & $0F`) before `Cpu::effect` executes the read or write once, and `Cpu::sample` captures `/IRQ` at `s = e` (selecting IRQ at opcode fetch using pre-opcode `I`, per [65SC02 CPU spec] §1.4). `Cpu::complete` retires the cycle at `end = g + c`. `Cpu::reissue` remains available if a future revision extends `DTACK` dynamically mid-cycle.
5. **Resumable completion:** Every intermediate boundary (`held proposal`, `grant..effect`, `effect..end`, and `end`) is serialized in `65SC` + `LXBD`. Saving, stopping, and restoring at any tick resumes without repeating effects, re-sampling lines, or double-charging cost.

### 2.3 Resolution of frozen-interface limits ([65SC02 CPU spec] §1.5)

[65SC02 CPU spec] §1.5 flags two hypothetical hardware cases not directly representable on the frozen `Proposal`/`Receipt` contract: (a) a CPU cycle with zero physical bus strobe (`U-2202`/`U-2203`), and (b) mid-cycle revocation of an already-granted access (`U-2208`). **This ADR keeps the frozen `top-6502` bus interface unchanged:**

1. **Strobe-free extra cycles:** All provisional Stage-1 extra cycles (`$5C`/multibyte NOPs, decimal tail, CMOS RMW dummy) execute as explicit `AccessKind::DummyRead` proposals (5 ticks, no page discount) with board-owned side-effect decode. If future silicon captures prove a truly strobe-free internal cycle on Lynx, the board handles it by marking that `DummyRead` side-effect-free on Lynx I/O decode — or, if cross-family semantics require a trait extension, via a coordinated amendment across M-A26, M-NES, M-LYNX, M-A52, and M-A78 per [65SC02 CPU spec] §2.
2. **Atomic granted cycles (no mid-cycle grant revocation):** Once granted at `g`, a CPU transfer runs atomically to `g + c`. LCD DMA bursts and DRAM refresh always preempt at the **next CPU cycle boundary** (holding the next proposal) and clear physical DRAM row availability so the next CPU fetch pays 5 ticks.

**Named tests (`#391`, `#393`):**
- `lynx_cpu_singlestep_wdc65c02_both_profiles` (`#391`): 100% pass across all 256 pinned files + exact `m65sc02.exceptions.tsv` hit counts on `M65sc02` and `M65sc02BitOps`, plus `$CB`/`$DB` fall-through and IRQ-suppression checks.
- `lynx_cpu_hold_reads_writes_and_resumable_receipt` (`#391`): holds reads and writes, stops and restores before grant, between grant and effect, between effect and completion, and at completion.
- `lynx_cpu_model_probe_cpu_lnx_test7` (`#391`, `#393`): verifies `FF 00 02 02` (Lynx I) vs `FE 01 01 01` (Lynx II).
- `lynx_board_page_mode_and_timer_arbitration_costs` (`#393`): verifies 4-tick vs 5-tick `$xxx0` boundaries, `MAPCTL.7` toggle (`page-mode.lnx` counts), DRAM row invalidation after DMA/refresh, `(slot - phase) & $0F` arbitration waits (`timers2.lnx`), and 8/15/5-tick Suzy/RCART costs.

---

## 3. Suzy contract (`top-suzy`)

### 3.1 Separate bus, sleep, and completion states (`#393`, `#398`)

Never collapse Suzy/Mikey handshaking into a single busy flag. Model all four registers as independent persisted states:

| State / register | Owner | Semantics |
| --- | --- | --- |
| `SPRGO` (`$FC91`) / `SPRSYS.0` (`sprite_busy`) | Suzy | Writing bit `0 = 1` starts the sprite engine and sets `sprite_busy = true` **even if `SUZYBUSEN == 0`** (if initial `SCBNEXT < $0100`, completes immediately). Writing bit `0 = 0` aborts a busy run and signals completion. Any `SPRGO` write clears `STOPONCURRENT`. Bit `2` enables `EVERON`. |
| `SUZYBUSEN` (`$FC90`, `bus_enabled`) | Suzy | Independent bus-permission bit (`0` = denied, `1` = eligible). Clearing `SUZYBUSEN` suspends Suzy without losing sprite state; setting it restores eligibility. |
| `CPUSLEEP` (`$FD91`, `cpu_sleeping`) | Mikey | Writing `$00` halts the CPU and grants the bus to Suzy **iff all four hold**: `sprite_busy && bus_enabled && !suzy_done_pending && (irq_pending & irq_mask) == 0`. CPU `I` flag does **not** block sleep refusal or wake. |
| `SDONEACK` (`$FD90`, `suzy_done_pending`) | Mikey | Persistent wake latch; resets to `true` at cold power-on. Cleared by **any** write to `$FD90`. Set to `true` **only** when Suzy completes or is aborted by `SPRGO.0 = 0`, waking the CPU with no IRQ. |

**Wake-on-IRQ invariant:** When `(irq_pending & irq_mask) != 0` while `cpu_sleeping == true`, Mikey wakes the CPU immediately (even with CPU `I = 1`) **without setting `suzy_done_pending`**. Suzy suspends in place (retaining partial SCB, source bitstream/FIFO, accumulators, warm-row history, and timing debt). After the ISR services and clears the IRQ and writes `$00` to `CPUSLEEP`, Suzy resumes from its exact suspended point **without requiring `SDONEACK`**.

### 3.2 Math unit (`#393`)

Implement Suzy's hardware multiply/accumulate/divide unit in `I-LYNX-CORE1` (`#393`) on the shared `$FC00–$FC2F` / `$FC52–$FC6F` register array: low-byte write clears paired high byte; `SIGN`/`ACCUMULATE` conversion on high-byte writes (`$8000` positive, `$0000` negative, stale-sign preservation on low-byte rewrite); `44`/`54`-tick multiply and `176 + 14 * clz(N:P)` (`400` for zero divisor) divide busy countdowns; and `SPRSYS.2` (`UNSAFE`) latched on math trigger and on any CPU access to `$FC00–$FC83` while math or sprites are busy.

### 3.3 Bus-cost model and bounded burst/batch rule (`#398`)

Implement the exact overlapping dual-budget model (RAM bus budget + internal pipeline readiness + serial work + queued 28-tick LCD DMA grants and 4-tick refresh boundary) specified in [Suzy spec] §§6–7.

**Burst/batch execution rule:** Suzy may advance uniform internal work by counts (e.g., rejected/clipped spans, uniform repeated pixel/packet runs) **ONLY** within a span `[t_start, t_bound)` where `t_bound` is bounded by the earliest of:

1. Any SCB header, optional-field, or palette fetch (including the `$xxFA` 6-byte page bug), skip, link/stop (`STOPONCURRENT`), quadrant switch, or source record offset boundary.
2. Any 4-byte source refill, packet-kind change, scaling count change, clip-state transition, transform step, or FIFO/merger readiness threshold that alters the next bus charge or LCD DMA overlap window.
3. Any video or collision RAM read/write that can alias live SCB, source, video, collision, or depository bytes. Stream order is always preserved even with no competing bus master (collision RAM updated before video RAM per generated pixel; depository collision store applied before `EVERON` RMW and before next-SCB fetch).
4. Any scheduled LCD DMA burst (`offset + 12 + 192*k` or line-0 prefetch), standalone 256-tick DRAM refresh, timer/audio borrow, UART bit clock, or any event capable of changing `irq_pending & irq_mask` (waking the sleeping CPU before Suzy advances past that tick).
5. Any CPU bus access, `SUZYBUSEN`/`SPRGO`/`CPUSLEEP`/`SDONEACK` change, math trigger/completion, or status/RAM probe.
6. Any frame cut, raster line/VBlank cut, input timestamp, scheduler horizon, debugger watchpoint, or savestate boundary.

Every batched step must yield identical ordered RAM writes, timing debt, and intermediate state at every reachable cut as single-transition execution.

### 3.4 Serializable continuations and staged sinks (`#393`, `#398`)

All Suzy state (register file, identity/loaded pen table, current FSM stage, active SCB/work pointers, quadrant, `HSIZ`/`VSIZ`/`TILT` accumulators, source bit buffer/FIFO, warm-row flags, bus/internal budgets, pending LCD stolen-tick queue, remaining debt ticks, `everon_seen`, `max_coll_id`, `STOPONCURRENT`, math countdown and sign latches) lives as `Pod` state in chunk `SUZY` (`top-state`). All RAM writes, probe events, and observer records flow through staged, rewindable ADR-0013 sinks so debugger stops, rollbacks, and rejected loads leave zero leaked side effects.

**Named tests (`#393`, `#398`):**
- `lynx_suzy_math_sign_accumulate_divide_and_unsafe` (`#393`): verifies signed/unsigned multiply, stale `C:D` sign, `$8000` positive, accumulate carry/warning, divide nonzero/zero timing, and `UNSAFE` latching (`math.lnx`).
- `lynx_suzy_handshake_sdoneack_and_irq_resleep` (`#398`): verifies all 10 `sdoneack.lnx` cases — ACK before/after `SPRGO`, sticky unacked done, IRQ wake with `I = 1` without setting `suzy_done_pending`, re-sleep without `SDONEACK`, idle `CPUSLEEP`, and `SUZYBUSEN = 0` suspension.
- `lynx_suzy_batch_equivalence_and_alias_order` (`#398`): compares batched execution against single-step transitions across `sprites1..5.lnx`, `$xxFA` palette truncation, overlapping source/video/collision/depository aliases, and mid-sprite IRQ/DMA/frame-cut stops.

---

## 4. Canonical intra-tick tie order (16 MHz master tick `t`)

Reconciling [Mikey spec] §8, [Suzy spec] §§6–7, [65SC02 CPU spec] §1.5, and [Cartridge hardware spec] into **one deterministic tie revision (`tie_rev = 1`)** at master tick `t`. An exclusive cut at `T = t` stops strictly **before** Phase 0, leaving all phases at `t` pending.

| Phase at tick `t` | Due work and deterministic resolution |
| --- | --- |
| **0. Cut, inputs, link snapshot** | Recognize an exclusive frame cut, horizon, or pre-effect debugger stop before any mutation at `t`. If proceeding, apply host inputs stamped at `t` in acceptance order (pad, Pause, power, cable plug). In `System<LynxLink>`, compute and freeze the immutable common ComLynx wired-AND snapshot from all seats' `< t` TX drive intents. |
| **1. Audio integration & PCM closure** | Integrate held audio stems over `[mixer.at, t)`. If `B(i + 1) == t`, close and emit canonical 48 kHz sample `i` using the **old** stems before any timer/audio borrow or CPU write at `t`. |
| **2. LCD pixel emission (12-tick grid)** | On active visible lines, if a 12-tick pixel transfer is due at `t`, emit the pixel from the already-buffered 4-bit pen using the **current (pre-write) palette**. Pixel emission precedes same-tick LCD DMA refill and same-tick CPU palette writes. |
| **3. Prescaler, timers, audio borrows & slot service** | Advance the 10-bit shared prescaler (`phase = (phase + 1) & $3FF`). Fire matching prescaler domains in ascending selector order `s = 0..=6` (`1 µs`..`64 µs`), clocking enabled units in ascending slot order `0..=11` (`Timers 0..=7`, then `Audio 0..=3`). On terminal borrow: reload/set `TIMER_DONE`, latch `irq_pending` (except T4 and Audio), queue pending link tick (`T0 -> T2 -> T4`, odd ring `T1 -> T3 -> T5 -> T7 -> Aud0 -> Aud1 -> Aud2 -> Aud3 -> T1`), clock audio LFSR/`AUDcOUTVAL`, and on **Timer 0 borrow** run horizontal-blank transitions using **pre-decrement `TIM2CNT`** (VBlank entry/exit, `REST`, `DISPADR & $FFFC` latch on VBlank line 2, line-0 initial DMA trigger, refresh-counter reset). Then service slot `phase & $0F`: clear transient `BORROW_IN`/`BORROW_OUT` (`&= $FC`) and consume queued linked ticks for that slot (Timer 2 consumes Timer 0's link tick on slot 2). |
| **4. ComLynx UART bit clock** | When Timer 4 ÷8 (or `MTEST0.4` 16-tick turbo clock) fires at `t`: **sample RX first** from the resolved wire (standalone: local TX level; `LynxLink`: Phase-0 common snapshot), updating RX shifter, 2-deep queue, 800 µs echo overrun window, `PARERR`/`FRAMERR`/`RXBRK`, and `RXRDY`; **then advance TX** (startup/shift/hold chain/`TXBRK`, updating `TXRDY`/`TXEMPTY` and staging new wire drive intent for `t + 1` in `LynxLink`). Re-evaluate level-sensitive UART IRQ bit 4 (`(TXINTEN && TXRDY) \|\| (RXINTEN && RXRDY)`). |
| **5. LCD DMA burst & DRAM refresh** | Bus mastership priority: **LCD DMA > DRAM refresh > CPU > Suzy**. If an LCD DMA burst (line-0 prefetch or regular burst `offset + 12 + 192*k`) starts at `t`, read 8 bytes from DRAM at `t` into the opposite 16-pen FIFO half, invalidate CPU DRAM row state, and claim 28 bus ticks (or queue 28 stolen ticks onto Suzy if Suzy holds the bus; active visible DMA with `DISPCTL.0 = 1` coalesces DRAM refresh). Otherwise, during VBlank or `DISPCTL.0 = 0`, if the 256-tick DRAM refresh counter expires at `t`, invalidate CPU DRAM row state and claim a 4-tick refresh stall. |
| **6. IRQ evaluation & `CPUSLEEP` wake** | Evaluate `effective_irq = (irq_pending & irq_mask) != 0`. If `cpu_sleeping && effective_irq`, immediately clear `cpu_sleeping` **without** setting `suzy_done_pending`; Suzy does **not** advance past `t`. |
| **7. CPU or Suzy transfer & cart/EEPROM edge** | **CPU awake:** (a) If a granted CPU cycle has `effect == t`, Mikey/Suzy/cartridge are already synchronized through Phases 1–6; execute the access once — `$FD00–$FD3F` timer/audio (including `CTLB.1` software borrow-in), `$FD80` `INTRST` (`irq_pending &= !val` immediately followed by UART bit-4 level re-latch), `$FD81` `INTSET`, `$FD87` `SYSCTL1` (`0 -> 1` on bit 0 shifts `IODAT.1` into `74HC164` and holds `74HC4040` at 0), `$FD8A–$FD8B` `IODIR`/`IODAT` (`AUDIN`/EEPROM `DI` or `DO`/100-poll busy counter), `$FD8C–$FD8D` `SERCTL`/`SERDAT`, `$FD90` `SDONEACK`, `$FD91` `CPUSLEEP` (evaluates all 4 sleep gates after commit), `$FDA0–$FDBF` palette (visible on pixels at `> t`), `$FC00–$FCFF` Suzy (`SPRGO`, `SUZYBUSEN`, math trigger, `RCART0`/`RCART1` data + `74HC4040` increment when `SYSCTL1.0 == 0` -> rising `A1` clocks Microwire `93Cxx` EEPROM when `A7 == 1`), `$FFF9` `MAPCTL`. Sample `/IRQ` if `sample == t`. (b) If `end == t`, call `Cpu::complete` and arbitrate the next proposal (holding if DMA/refresh/sleep blocks, else granting with §2.2 cost). Advance active Suzy math countdown unless CPU just woke in Phase 6. <br>**CPU sleeping & Suzy eligible:** Apply pending LCD DMA stolen ticks/grants, advance Suzy math countdown and sprite FSM for tick `t` (collision RAM before video RAM; depository before EVERON). If Suzy completes at `t`, set `suzy_done_pending = true`, clear `sprite_busy`/`SPRGO.0`/`cpu_sleeping` (CPU arbitrates at `t + 1`). |

### Mandatory `t−1 / t / t+1` tie tests

Every row below **must** be tested at exclusive cuts `t − 1`, `t`, and `t + 1` around the tied master tick `t`, asserting identical ordered receipts, registers, RAM, and canonical A/V across straight, split, restored, and `Inspect`-armed runs (at `t`, both tied effects are still pending):

| Named `t−1 / t / t+1` test | Tied events & distinguishing observation | Owning issue(s) |
| --- | --- | --- |
| `lynx_tie_timer_borrow_and_cpu_reg_access` | CPU R/W to `$FD00–$FD3F` waits `(slot - phase) & $0F` ticks and observes post-borrow `CNT`/`CTLB` at `e = t` | `#393` |
| `lynx_tie_prescaler_domain_and_slot_order` | Coincident prescaler domains (phase 17: 1/2 µs; phase 120: 8/16 µs) clock in `s = 0..=6`, `slot = 0..=11` order before slot-`1`/`8` link expiry | `#393` |
| `lynx_tie_timer0_borrow_and_timer2_link` | Timer 0 borrow executes VBlank/HBlank transitions with pre-decrement `TIM2CNT`; Timer 2 consumes queued link tick on slot 2 | `#393`, `#394` |
| `lynx_tie_irq_latch_and_cpu_intrst_intset` | Timer borrow latching `irq_pending` vs CPU `$FD80` `INTRST` / `$FD81` `INTSET` and opcode-fetch `/IRQ` sample | `#393` |
| `lynx_tie_cpusleep_irq_wake_and_suzy_tick` | Enabled Mikey IRQ on tick `t` wakes sleeping CPU without setting `suzy_done_pending` and halts Suzy before Phase 7 | `#393`, `#398` |
| `lynx_tie_suzy_complete_and_cpusleep_sdoneack` | Suzy completion sets `suzy_done_pending` and wakes CPU; subsequent `CPUSLEEP` without `SDONEACK` does not re-halt | `#393`, `#398` |
| `lynx_tie_suzy_ram_write_and_lcd_dma_burst` | LCD DMA burst at `t` reads pre-Phase-7 DRAM and queues 28 stolen ticks onto Suzy before Suzy's tick-`t` RAM write | `#394`, `#398` |
| `lynx_tie_lcd_pixel_and_dma_burst` | 12-tick pixel transfer at `t` emits from existing pen FIFO half before 28-tick DMA burst refills the opposite half | `#394` |
| `lynx_tie_palette_write_and_lcd_pixel` | Pixel at `t` uses pre-write `GREENn`/`BLUEREDn`; pixel at `t + 12` reflects CPU palette write committed in Phase 7 of `t` | `#394` |
| `lynx_tie_dram_refresh_and_cpu_page_mode` | 256-tick standalone refresh (4 ticks in VBlank/`DISPCTL.0 = 0`) invalidates CPU DRAM row (next fetch 5 ticks); active visible DMA coalesces refresh | `#393`, `#394` |
| `lynx_tie_audio_borrow_and_pcm_closure` | Audio LFSR borrow or CPU `AUDcOUTVAL` write at `t == B(i + 1)`: sample `i` closes on old stem; new stem applies from `t` onward | `#400` |
| `lynx_tie_uart_bit_clock_rx_tx_and_cpu_serdat` | UART RX samples before TX shifts on tick `t`; CPU `INTRST` clears bit 4 then UART immediately re-latches if level active | `#403` |
| `lynx_tie_cart_sysctl1_strobe_and_rcart_counter` | `SYSCTL1.0` `0 -> 1` shifts `IODAT.1` into `74HC164` and holds `74HC4040` at 0; `RCART0`/`RCART1` reads/writes increment counter only when strobe is 0 | `#396` |
| `lynx_tie_eeprom_iodat_and_microwire_clk` | `RCART0` increment crossing `A1` rising edge (Microwire `CLK`) while `A7 == 1` (`CS`) latches `IODAT.4` (`DI`) or shifts `DO` before subsequent `IODAT` poll | `#401` |
| `lynx_tie_comlynx_wire_snapshot_and_contention` | Multi-seat wire snapshot settles in Phase 0 before RX sampling in Phase 4; new TX drive takes effect on shared wire at `t + 1` | `#408` |

---

## 5. Frame cut (ADR-0005 §2.1 prediction + cap)

`System<Lynx>` keeps **ADR-0005 §2.1 prediction** unchanged (epic decision D4). No amendment to ADR-0005 §2.1 is needed:

- **Versioned replay identity:** `Family::Lynx` records `frame_cut = 1` in movie headers and netplay handshakes (matching Mega Drive, SMS/GG, NGCD, NGP, and Neo Geo; distinct from A2600 `2` and GB `3`). Reject any mismatch before playback or state load.
- **Field edge:** The exclusive tick `T` immediately before **VBlank line 0 entry** — the Timer 0 terminal borrow at which `TIM2CNT == 0` ([Mikey spec] §3.2). Because `T` is exclusive and Phase 0 host inputs precede Phase 3 timer borrows and Timer 2's linked vertical IRQ (bit 2, slot 2), pad inputs stamped at `T` are visible before the vertical interrupt becomes pending.
- **Pure prediction (`System<Lynx>::next_frame_cut(&self) -> Time`):**
  1. Starting from the current state at `now`, simulate the pure countdown of Timer 0 and Timer 2 (using current shared 10-bit prescaler phase, `TIM0CNT`/`TIM0BKUP`/`TIM0CTLA`/`TIM0CTLB`, `TIM2CNT`/`TIM2BKUP`/`TIM2CTLA`/`TIM2CTLB`, and any queued linked ticks) **assuming no intervening CPU writes**.
  2. Find the earliest tick `T_pred > now` at which Timer 0 executes a terminal borrow with `TIM2CNT == 0`.
  3. **Keep the target on mid-frame retime:** Once `run_frame` selects `target = next_frame_cut()`, `Play` runs to that exact `target` even if the guest modifies `TIM0BKUP`, `TIM2BKUP`, or timer control registers mid-frame (ADR-0005 §2.1 rules 2–3). The next frame predicts freshly from the post-`target` state.
- **Cap for missing, stopped, or late edges (`FIELD_MAX = 400,000` ticks):**
  - If no `T_pred` is reachable (e.g., display enabled with Timer 0 or Timer 2 stopped, one-shot `TIMER_DONE` stalled, Timer 2 unlinked and stuck nonzero, or absurdly huge backup intervals) OR if `T_pred - now > FIELD_MAX`, return `now.saturating_add(FIELD_MAX)`.
  - **Preservation guarantee:** Reaching a capped cut sets `FieldInfo::aligned = false` and **never** resets timers, never fabricates a VBlank/IRQ, never drops or alters PCM samples (`[start, end)` stays contiguous), and never discards partial raster lines or EEPROM/cartridge side effects.
- **`Play` stop path, alignment, partial output, and debugger retention:**
  - `Play` advances to `target` in one uninterrupted run (`System::run_until`) with zero observer overhead.
  - `Inspect` uses `run_lynx_stoppable` (following the NGCD stoppable-runner precedent). When a breakpoint, watchpoint, or step stops at `S < target`, `LynxSession` retains `target` and the `[F, S)` video/audio prefix unchanged across debugger stops and resumes to the exact same `target` on continuation.
  - `FieldInfo::aligned` is `true` iff both `start` and `end` landed on genuine VBlank-line-0 field edges (`T_pred` reached without mid-frame retime or `FIELD_MAX` cap). Unaligned fields preserve partial lines (`FieldCut` in `FieldInfo::start_cut`) and emit all lines in canonical emission order. A mid-frame `File` load lacking its opening prefix marks that first interval `complete = false` and omits its `VID2` digest.

**Named tests (`#393`, `#394`, `#400`, `#405`):**
- `lynx_cut_predict_standard_50_60_75hz` (`#393`): exact predicted cuts for 50 Hz (`319,200`), 60 Hz (`267,120`), and 75 Hz (`213,360`) settings, exclusive before vertical IRQ.
- `lynx_cut_midframe_retime_keeps_target` (`#393`, `#394`): mid-frame `TIM0BKUP`/`TIM2BKUP` write keeps the original `target`, sets `aligned = false`, retains partial line fragments, and realigns on the following prediction.
- `lynx_cut_stalled_timers_cap_preserves_pcm_and_effects` (`#393`, `#400`): stopped Timer 0, stopped Timer 2 with `DISPCTL.0 = 1`, and oversized backups all cut cleanly at `now + 400_000` with exact contiguous 48 kHz PCM and intact timer/EEPROM state.
- `lynx_cut_debugger_stop_retains_target_and_prefix` (`#393`, `#394`, `#405`): stops mid-line and mid-SCB inside `[F, target)`, resumes to the exact same `target`, and matches a straight `Play` run bit-for-bit.
- `lynx_cut_replay_identity_rejects_mismatch` (`#405`): movie/netplay rejects `frame_cut != 1` before playback or state load.

---

## 6. Pacing and dynamic `AvInfo::fps`

### 6.1 Emulated-tick deadlines, bounded audio, and presenter policy (`#405`, `#407`)

- **Wall-clock pacing from 16 MHz ticks (D5):** `LynxSession` reports `ticks_per_second = 16_000_000` to [`top-runtime`][pacing]. Deadlines derive strictly from elapsed emulated ticks `cut.edge - anchor_edge`, never from frame count × rounded duration. Host lateness exceeding `SLIP_LIMIT` (`50 ms`) re-anchors host time at the current edge without skipping emulated ticks or disturbing PCM continuity.
- **Bounded audio buffering:** Each completed interval submits its exact indexed 48 kHz `PcmBatch` (`~640` pairs at 75 Hz, `~801` at 60 Hz, `~958` at 50 Hz, `<= 1,201` at `FIELD_MAX`) into `top-runtime`'s audio ring (`60 ms` target / `120 ms` capacity, ±0.5% dynamic rate controller).
- **Presenter drop/repeat and VRR:**
  - **VRR displays:** Run on the wall-clock emulated-tick `Pacer` and present every completed picture at native cadence (50 / 60 / 75 Hz).
  - **Fixed-refresh displays (e.g., 75 Hz Lynx on a 60 Hz monitor):** Run on the wall-clock `Pacer` with a non-blocking mailbox presenter that always shows the latest completed picture — **dropping** superseded pictures when guest cadence exceeds host refresh (~1 in 5 frames for 75 Hz on 60 Hz) and **repeating** the previous picture when host refresh exceeds guest cadence (50 Hz on 60 Hz).
  - **Optional fixed-vsync lock (`vsync_interval`, 0.2% window):** May engage only when display refresh lies within 0.2% of an integer multiple of the current steady `AvInfo::fps` (e.g., 59.898 Hz on 60 Hz = `0.170%` fits; 74.986 Hz on 75/150 Hz = `0.019%` fits; 50.125 Hz on 50 Hz = `0.251%` misses and stays on timer) **and** `CadenceWindow` confirms 16 consecutive aligned frames at that exact period. Any unaligned frame, rate change, VRR, or discontinuity drops immediately back to the wall-clock pacer.

### 6.2 Dynamic exact-ratio `AvInfo::fps` and host notification (`#405`, `#407`)

- **Exact rational formula:** At cold power-on (before boot ROM timer setup) `AvInfo::fps` initializes to standard **`200,000 / 3,339` Hz** (`≈ 59.898173 Hz`). Whenever an **aligned** frame finishes with Timer 0 non-linked (`COUNT_EN = 1`, `RELOAD_EN = 1`, `P_0 = (TIM0BKUP + 1) * (16 << TIM0_CLK_SRC)` ticks) and Timer 2 linked to Timer 0 (`COUNT_EN = 1`, `RELOAD_EN = 1`, `N_2 = TIM2BKUP + 1` lines) such that `F_ticks = P_0 * N_2 <= FIELD_MAX`, compute the exact reduced ratio:

$$\text{fps} = \frac{16{,}000{,}000 / g}{F_{\text{ticks}} / g}, \qquad g = \gcd(16{,}000{,}000,\, F_{\text{ticks}})$$

  Examples: `T0=158, T2=104` (`267,120` ticks) -> `200,000 / 3,339` Hz; `T0=189, T2=104` (`319,200` ticks) -> `20,000 / 399` Hz (50.125 Hz); `T0=126, T2=104` (`213,360` ticks) -> `200,000 / 2,667` Hz (74.986 Hz).
- **Exact change condition (2-frame stability hysteresis):** `LynxSession` updates its cached `AvInfo::fps` ONLY when **two consecutive aligned frames** measure the same new `F_ticks` (preventing transient 1-frame glitches during mode setup while updating within 27–40 ms on real 50/60/75 Hz transitions), or immediately after `load_state` / `reset` from the restored steady timer state. When timers are stopped or capped at `FIELD_MAX`, `AvInfo::fps` holds its last valid rate.
- **Host notification without polling core internals:** `LynxSession` exposes the updated exact `Ratio` solely through the public [`CoreSession::av_info()`][host-api] trait method (never exposing `top-core` timers or registers to the runtime/UI). At each completed frame boundary in [`top-runtime::driver`][driver], the driver compares `session.core().av_info().fps` against `status.content_rate`. On inequality, the driver updates `status.content_rate` and `field_period`, clears `CadenceWindow`, re-evaluates `vsync_interval` (falling back to timer pacing if the new rate misses the 0.2% window), refreshes rewind field capacity, and emits `Discontinuity::PacingChanged` / status update to the UI. Presentation rotation (`160×102` vs `102×160`) updates `AvInfo::{width,height,aspect}` through the exact same public boundary.

**Named tests (`#405`, `#407`):**
- `lynx_pacing_50_60_75hz_and_midrun_rate_change` (`#405`): drives sustained 50, 60, and 75 Hz and a mid-run 60 -> 75 -> 50 Hz switch, verifying exact reduced `AvInfo::fps`, native speed, contiguous PCM, and bounded ring depth.
- `lynx_pacing_75hz_on_60hz_drop_repeat_and_vrr` (`#405`): verifies 75 Hz on fixed 60 Hz drops superseded frames cleanly on the wall-clock pacer, 50 Hz repeats without audio underrun, and VRR presents every native frame.
- `lynx_av_info_fps_notification_no_core_poll` (`#405`, `#407`): verifies `top-runtime::driver` reacts to `AvInfo::fps` and portrait/landscape `AvInfo` dimension changes strictly through `CoreSession::av_info()`, resetting `CadenceWindow` and dropping fixed vsync on mismatch.

---

## 7. `System<LynxLink>` for ComLynx (2–8 seats)

Generalizing the `System<GgPair>` precedent ([ADR-0015], [`gg_pair.rs`][gg-pair]) to 2–8 independently timed consoles (epic decision D12):

1. **Single core composition (`#408`, `#410`):** `System<LynxLink>` in `top_core::lynx::link` contains `N ∈ 2..=8` ordered `Lynx` seats (`Seat 0 .. Seat N-1`) sharing one `DomainId::Lynx` 16 MHz timeline (`t = 0` common origin) and one open-collector wired-AND ComLynx bus. Each seat carries its own `LynxModel` (Lynx I and Lynx II may be mixed), cartridge, boot ROM, durable seed, and independent Timer 0/2 LCD refresh and Timer 4 UART baud rates. `I-LYNX-LINK1` (`#408`) implements `N = 2`; `I-LYNX-LINK2` (`#410`) scales to `2..=8` with per-seat saves, movies, claims, and audio focus; `F-LYNX-LINK` (`#412`) delivers the desktop link UI.
2. **Earliest-deadline scheduling across seats and wire:** Each seat `s` exposes its next wire-observable deadline `d_s` (UART bit clock / TX drive change, RX sample, `SERCTL`/`TXOPEN`/`TXBRK` write, `NOEXP` read, stamped input, or the common target cut `T`). The coordinator steps to `t_next = min(T, min_s(d_s))`; seats may advance independently up to `t_next` with zero cross-seat reads before `t_next`. Reversing seat iteration order (`0..N` vs `(0..N).rev()`) must produce byte-identical wire levels, registers, RAM, and A/V digests.
3. **Common pin snapshot, wired-AND contention, and local echo (`U-2263`, `U-2264`):**
   - At tick `t` (Phase 0), compute one immutable `wire_level(t)` as the bitwise AND of all connected seats' `< t` drive intents: idle/released = `1`; any seat with `TXOPEN == 1` driving bit `0` or `TXBRK == 1` pulls `wire_level(t) = 0`; a seat with `TXOPEN == 0` does not drive the external wire low (`U-2264`), while its own receiver samples `local_tx_level && wire_level(t)`.
   - `NOEXP` (`IODAT.2` when `IODIR.2 == 0`) reads `0` (cable present) on all connected seats (and `1` on standalone `System<Lynx>`).
   - In Phase 4, every seat sampling RX reads the immutable Phase-0 snapshot (guaranteeing **local self-echo** and identical bus observation across all seats). Any seat changing TX drive at `t` stages its new drive intent to become visible on the shared wire at **`t + 1`**.
   - **Contention:** Simultaneous aligned equal-rate frames produce their bitwise AND (`$AA & $CC = $88` with valid even parity on all receivers); offset frames or overlapping breaks produce altered bytes, `PARERR`, `FRAMERR`, or `RXBRK`. No hardware collision flag exists.
4. **Common exclusive frame cut on a designated seat:** `System<LynxLink>` designates one `anchor_seat` (`0..N`, default `0`). `next_frame_cut()` returns the anchor seat's ADR-0005 §2.1 predicted cut (capped by `FIELD_MAX = 400,000`). All `N` seats advance synchronously to that exact common exclusive tick `T`. Non-anchor seats (which may run at different refresh rates, e.g., 50 Hz vs 75 Hz, or be stalled) preserve their partial rasters across `T`, emit `0`, `1`, or more completed pictures during `[start, T)`, and display their latest completed picture (holding the prior picture if 0 completed in that slice). All `N` seats emit aligned 48 kHz PCM over identical sample index ranges; host audio focus selects the seat routed to the stereo output sink.
5. **Serialized wire & per-seat state and isolated saves:** Chunk `LXLK` stores `seat_count`, `anchor_seat`, cable-connected mask, `wire_level`, per-seat staged TX intents, and pending wire edge, followed by `N` ordered seat subtrees. Seat `0` uses the standalone durable save slot; seats `1..N-1` use seat-qualified slots (`-link-2` .. `-link-8`), preventing save collisions even when multiple seats run identical cartridge SHA-1s.

**Named tests (`#408`, `#410`):**
- `lynx_link_reversed_seat_order_invariance` (`#408`): asserts identical state/A/V hashes when stepping seats `0..N` vs `(0..N).rev()`.
- `lynx_link_wired_and_contention_and_local_echo` (`#408`): runs `uart4.lnx` plus aligned `$AA & $CC -> $88`, offset-frame `FRAMERR`/`PARERR`, phased `TXBRK`, and `TXOPEN = 0`/`NOEXP` probes.
- `lynx_link_mixed_baud_and_mixed_refresh_rates` (`#408`): mixes 50 Hz and 75 Hz seats plus a stalled seat across the anchor cut, verifying partial raster retention and aligned PCM indices.
- `lynx_link_mid_byte_stop_and_restore` (`#408`): stops and restores mid-byte during contention and compares against a straight run.
- `lynx_link_eight_seat_split_restore_and_isolated_saves` (`#410`): runs 8 seats across split/restore with identical cartridges, verifying zero save-slot collision and 4-seat single-thread performance within budget.

---

## 8. State identity and deterministic cold power-on

### 8.1 Compatibility identity and state chunks (`#393`..`#410`)

Follow [ADR-0003]. Compatibility identity binds:

- **Standalone `System<Lynx>`:** `LynxModel` (`LynxI`/`LynxII`, fixing CPU profile, `MIKEYHREV`, `MAPCTL` readback, mono/stereo mixer, `REST` blanking), boot mode (`StockBootRom(sha256)` vs optional HLE boot vs registered BLL hack ID), cartridge normalized payload SHA-256 + resolved `BoardProfile` (bank page sizes, `AUDIN`, Bank-1 NVRAM / `LNX2` RAM geometry, EEPROM chip/org), durable cold seed + seed policy, `tie_rev = 1`, `frame_cut = 1`, `mixer_rev = 1`, active hacks, schema version, and `behaviour_epoch = 1`.
- **Linked `System<LynxLink>`:** Distinct link machine tag, `seat_count` (`2..=8`), `anchor_seat`, and the ordered vector of per-seat identities `[0..N]`.

| Chunk tag | Initial ver | Owner / cut | Persisted state |
| --- | ---: | --- | --- |
| `LXBD` | `1` | `#393` | Board frontier (`DomainId::Lynx`), `MAPCTL`, DRAM row/page-mode open state, bus master/stall counters, host input queue/cursors, 64 KiB DRAM keyed block. |
| `65SC` | `1` | `#391`/`#393` | `top-6502` CMOS CPU snapshot (profile discriminant, registers, pending proposal/hold/receipt/effect/sample state). |
| `MIKY` | `1` | `#393` | Timers 0–7, 10-bit shared prescaler phase, queued link ticks, `irq_pending`/`irq_mask`, `IODIR`/`IODAT`, `SYSCTL1`, `CPUSLEEP`/`suzy_done_pending`, refresh counter. |
| `LXLC` | `1` | `#394` | `DISPCTL`, `PBKUP`, `DISPADR` + latched address, `GREEN0–F`/`BLUERED0–F`, 32-pen double-buffered FIFO, partial line/pixel/burst cursors, `REST` blanking latch. |
| `SUZY` | `1` | `#393`/`#398` | Register array (`$FC00–$FC2F`), math countdown/sign/`UNSAFE`, `SPRGO`/`SUZYBUSEN`/`SPRSYS`/`STOPONCURRENT`, pen table, full sprite FSM continuation and LCD stolen-tick queue. |
| `LXAU` | `1` | `#400` | Audio channels 0–3 (LFSR, taps, timers, `VOL`, `OUTVAL`, integrate/ultrasonic flags) and Lynx II `ATTEN_A–D`, `MPAN`, `MSTEREO`. |
| `LMXR` | `1` | `#400` | Exact rational 48 kHz mixer (`index`, `at`, `phase_rem`, `partial_area: [i64; 2]`, held stems and active ear weights). |
| `LXUA` | `1` | `#403` | ComLynx UART (`SERCTL`, TX shift/holding/delays/`TXBRK`, 2-deep RX queue, 800 µs echo overrun timer, `MTEST0.4` turbo flag). |
| `LXCT` | `1` | `#396`/`#401` | `74HC164` shifter, `74HC4040` ripple counter, `AUDIN` latch, keyed Bank-1 NVRAM / `LNX2` RAM blocks, `93Cxx` Microwire FSM + keyed EEPROM block + 100-poll busy counter. |
| `LXLK` | `1` | `#408`/`#410` | Link topology (`seat_count`, `anchor_seat`, cable mask), `wire_level`, per-seat staged TX intents, next wire edge, and `N` ordered seat subtrees. |

### 8.2 `Slot`, `Positional`, `File`, atomic rejection, and append-only `schemas/*.lock`

- **`Slot`:** Same-instance scalar continuations + stamped DRAM/NVRAM/EEPROM pages at any exclusive cut (mid-hold, mid-SCB, mid-line, mid-UART-byte).
- **`Positional`:** Fixed-size per resolved machine for rewind and run-ahead.
- **`File`:** Compatibility identity header first, versioned chunks by stable instance path and block key, checksums, immutable ROM/boot ROM referenced by SHA-256 only (zero copyrighted bytes in state files).
- **Atomic rejection (`caps().preserves_state_on_load_failure == true`):** Stage and validate full decode — machine tag, media/firmware digests, epoch, chunk versions, lengths, checksums, domain/cut, phase invariants (`prescaler < 1024`, `phase_rem < 3`, `pixel <= 160`, valid CPU/Suzy/UART continuation states, link seat count and anchor bounds) — **before** mutating live state. Any error leaves live machine state, output cursors, observer state, and durable saves completely untouched.
- **Append-only `schemas/*.lock` & `standalone_ids.rs`:** Each chunk introduction or layout change appends to [`schemas/*.lock`][schema-lock] and refreshes [`standalone_ids.rs`][standalone-ids] (bump chunk version for layout changes, bump `behaviour_epoch` for semantic changes). Non-Lynx families' entries remain byte-for-byte identical. `I-LYNX-PLUMB` (`#389`) adds zero rows to `schemas/*.lock` or `standalone_ids.rs`.

### 8.3 Deterministic cold power-on (`#393`)

Power is the only machine reset (`ResetKind::PowerOn`; `ResetKind::Soft` returns `EventError::Unsupported` without mutating state, per D11 / [Board I/O spec] note 1). No wall-clock time, host entropy, or thread timing may enter `top-core`:

1. Initialize undefined hardware power-on state — 64 KiB DRAM, undefined 65SC02 registers/flags (`A`, `X`, `Y`, `S`, undefined `P` bits), and Mikey's initial shared prescaler phase (`1..=7` master ticks, [Mikey spec] §1.2) — from a versioned deterministic byte stream keyed by `(durable_seed, LynxModel, seat_index, region_tag, offset)`.
2. Apply all documented/provisional reset latches explicitly after seeded fill: CPU `I = 1`, `D = 0`; `MAPCTL = $00` (overlays active, page-mode discount off until first `MAPCTL` write per `U-2207`); `SYSCTL1 = $02`; `IODIR = $00`; `DISPCTL = $00`; `SERCTL` control `$00` / status `$A0`; `suzy_done_pending = true`; provisional palette `$FFF` and zeroed Suzy register array with identity pen table (`U-2221`, `U-2230`, `U-2265`).
3. Begin execution with the 7-cycle 65SC02 reset sequence reading `$FFFC/$FFFD` from the mapped 512-byte boot ROM overlay.

**Named tests (`#389`, `#393`, `#408`):**
- `lynx_state_slot_positional_file_roundtrip` (`#393`, extended in `#394`, `#398`, `#400`, `#401`, `#403`, `#408`): round-trips all three state forms at mid-hold, mid-line, mid-SCB, mid-sample, and mid-UART-byte cuts.
- `lynx_state_atomic_rejection_preserves_live_state` (`#393`, `#408`): feeds corrupt checksum, truncated chunk, wrong model/ROM digest, out-of-range phase, and wrong seat count into `load_state` and asserts live state, outputs, and durable buffers remain byte-identical.
- `lynx_cold_power_on_deterministic_seed` (`#393`): asserts identical seeds produce identical cold boot traces and different seeds differ only in documented undefined inputs.
- `lynx_plumb_preserves_non_lynx_standalone_ids` (`#389`, `#393`): confirms pre-existing families' `standalone_ids` goldens and `schemas/*.lock` rows are unchanged byte-for-byte.

---

## 9. Firmware (`lynx-boot`), optional HLE boot, and BLL `.o` boundaries

### 9.1 `lynx-boot` firmware slot (`#389`, `#393`, `#407`, `#446`)

- Add `Slot::LynxBoot` (key `"lynx-boot"`, exact length `512` bytes) to [`crates/top-content/src/firmware.rs`][firmware] (with family catalogue module `crates/top-content/src/firmware/lynx.rs` following the `ngp.rs`/`a2600.rs` pattern).
- Identify strictly by exact SHA-1 (never by filename or 512-byte size alone; zero ROM bytes committed anywhere in the repo):
  - Primary stock boot ROM: `e4ed47fae31693e016b081c6bda48da5b70d7ccb` (`$FFF9 = $80`).
  - Alternate stock boot ROM (differing only at byte `$1F9`): `de60f2263851bbe10e5801ef8f6c357a4bc077e6`.
- **Mandatory for stock cartridge boot (D7):** Stock `.lnx`, `LNX2`, and `.lyx` cartridges boot exclusively through the verified 512-byte boot ROM at `$FE00–$FFFF`. Missing, wrong-length, or unknown-digest firmware fails preflight with a typed diagnostic pointing desktop users to Settings -> Firmware (`#407`) without mutating any running session.
- **Optional HLE boot (deferred to `#446`, D7):** When implemented in `#446`, expose it as an explicit boot-time `MachineAltering` alternative (following `ngp.hle_bios` and [ADR-0005](0005-presentation-enhancement-integrity.md) §8.2 — **not** a `HACK-NNNN` entry in [`docs/process/HACKS.md`][hacks] or [`docs/hacks/REGISTRY.toml`][hack-registry]), off by default whenever a verified `lynx-boot` image is available, bound into machine/File identity, displayed visibly in UI/logs/`IntegrityReport`, and **refused under all integrity claims**.

### 9.2 BLL `.o` direct load (`#401`, D8)

BLL `.o` (`BS93`) executables carry no encrypted cartridge bootstrap and cannot boot through the stock boot ROM.

- **Pre-mutation validation (all checks precede any DRAM or register write):**
  1. `bytes.len() > 10`.
  2. `bytes[0..2] == [0x80, 0x08]` AND `bytes[6..10] == *b"BS93"`.
  3. Decode big-endian `load_addr = u16::from_be_bytes([bytes[2], bytes[3]])` and `total_len = u16::from_be_bytes([bytes[4], bytes[5]])`.
  4. Require `total_len > 10` and `bytes.len() >= usize::from(total_len)` (reject truncated payloads).
  5. Require `usize::from(load_addr) + usize::from(total_len - 10) <= 0xFC00` (reject 16-bit wraparound and `$FC00–$FFFF` hardware/ROM overlap before touching DRAM; `U-2258`).
- **Registered hack gate:** `#401` registers `HACK-NNNN` (next free ID after `HACK-0028` at merge time; `top_bus::HackId::LynxBllDirectLoad` + ledger + `REGISTRY.toml`, `default = true` for BLL media, disable-able so strict mode refuses BLL cleanly). It loads the validated payload into DRAM at `load_addr`, synthesizes documented post-boot CPU/Mikey state (`PC = load_addr`, `S = $FF`, `P = $34`, `TIM0BKUP = $9E`, `TIM0CTLA = $18`, `TIM2BKUP = $68`, `TIM2CTLA = $1F`, `DISPCTL = $09`, `PBKUP = $29`, `MAPCTL = $0C`), binds its own launch identity, and is **refused under all integrity claims**.
- **Epyx headerless development carts (`U-2258`):** Classified explicitly (`410`/`512` leading `$00` bytes); never silently bypass the boot ROM without an explicit registered hack gate.

**Named tests (`#389`, `#393`, `#401`, `#446`):**
- `lynx_firmware_slot_sha1_and_missing_refusal` (`#389`, `#393`): accepts both stock SHA-1 digests regardless of filename; rejects missing, wrong-size, and unknown-512 B placeholders.
- `lynx_bll_validation_rejects_before_mutation` (`#401`): rejects bad magic, `total_len <= 10`, truncated file, `$FFFF` wraparound, and `>= $FC00` overlap while leaving live DRAM/registers untouched; validates `mailbox.o` matches `mailbox.lnx` (`54 4F 50 01 42` at `$0080–$0084`).
- `lynx_bll_hack_registered_and_refused_under_claims` (`#401`, `#405`): verifies `HackId` visibility, disable-able strict refusal, and unconditional refusal under `Hardcore`/`Ranked`/`Verify`.
- `lynx_hle_boot_refused_under_claims` (`#446`): verifies HLE boot matches stock post-boot state digest on test ROMs, never overrides an available verified `lynx-boot`, and is refused under claims.

---

## 10. Single cartridge-family resolver

One pure resolver in [`top_cart::lynx`][Media & catalogue spec] (driven through `top-content` for files and archives) serves **every consumer**: library scan, desktop open (`#407`), headless `top-run` (`#405`), and future libretro `tower_lynx` (`#449`). Because Lynx ROMs are at most `2 MiB` and `.lyx` files have no header, scan and launch always hash the **complete uncompressed payload** (never classifying by a 32 KiB prefix).

### Deterministic precedence (D6)

1. **Explicit override wins unconditionally:** User or manifest overrides for container format, bank page sizes, `AUDIN`, Bank-1 NVRAM, EEPROM (`93C46`–`93C86` × `x16`/`x8`), rotation (`None`/`Cw90`/`Ccw90`), or `LynxModel` win over headers and catalogue. Unsupported explicit hardware (e.g., GameDrive / ElCheapoSD command APIs, `U-2257`, because host FS I/O is forbidden inside `top-core`) returns a typed `UnsupportedHardware` error rather than silently falling back.
2. **Foreign and firmware rejection:** Reject empty inputs, archive containers, foreign console signatures, and both 512-byte `lynx-boot` SHA-1 digests (`Foreign::Firmware`).
3. **Hash-first catalogue lookup ([catalogue.tsv], `topemu-lynx-facts/v1`):** Look up the full uncompressed SHA-1; if a valid 64-byte `.lnx` v1 header is present and the full SHA-1 misses, also look up the stripped payload `&bytes[64..]` SHA-1. On a `.lnx` catalogue hit, cross-validate every header field against the catalogue row: when a legacy Handy-era header zeroes `$3B..$3F` or contradicts the catalogue on `AUDIN`, EEPROM, Bank-1 NVRAM, or rotation, adopt the verified catalogue profile and emit `HeaderCatalogueMismatch`.
4. **Container magic dispatch (unlisted hashes):**
   - `"LNX2"` (len `> 64`, version `1`): parse 4 bank descriptors (`ROM`/`RAM`/`RAM_PERSISTENT`), EEPROM, Lynx II flag (`$3B.0`), rotation, and SD API check.
   - `"LYNX"` (len `> 64`, version `1`): reject `version != 1` as `InvalidImage` (never falling through to `.lyx`); validate page sizes, rotation (`$3A`: `0=None`, `1=Cw90`, `2=Ccw90`, warn on `> 2`), `AUDIN` (`$3B.0`), EEPROM (`$3C`: bit 7 = `0` is **16-bit**, bit 7 = `1` is **8-bit**; validate bits `5..3 == 0` and `(b & 7) <= 5`), and virtually `$FF`-pad short payloads at access time without altering raw bytes or SHA-1/SHA-256 digests.
   - `[$80, $08]` + `"BS93"` at `$06..$09`: validate BLL `.o` strictly (§9.2) and resolve `BootMode::BllDirectLoad`.
5. **Unlisted raw `.lyx` structural probe & ambiguity rule (never guess silently):**
   - Check for a valid stock RSA encrypted boot frame (`1 <= (256 - b0) <= 5`, marker `$15`, running accumulator `0`) or Epyx headerless frame (`410`/`512` leading `$00`).
   - `64 KiB` -> unambiguous single-bank `256 B` pages.
   - `128 KiB` (`512 B` single-bank pages) / `256 KiB` (`1024 B` single-bank pages) / `512 KiB` (single-bank `2048 B` pages vs `AUDIN`-banked `2×256 KiB`) / `1 MiB` (`AUDIN` `2×512 KiB` vs dual-bank) -> return typed `AmbiguousRawGeometry` listing every plausible geometry. This ADR intentionally adopts strict `AmbiguousRawGeometry` for unlisted `128 KiB` and `256 KiB` raw dumps as well (stricter than the media spec's provisional-with-warning wording) so the resolver never guesses silently. Desktop (`#407`) opens the explicit-geometry dialog (cancelling preserves any running session); headless/strict mode requires an explicit override.
   - Any other unlisted raw size without a valid header or boot frame -> `Err(Foreign::NotCartridge)` or `Err(AmbiguousMedia)`.
   - Extensions (`.lnx`, `.lyx`, `.o`) are advisory only and never override magic bytes, catalogue facts, or explicit overrides.

### Durable save interoperability (`#401`, `#405`)

- **Microwire `.e2p` (`93C46`–`93C86`):** Exact chip byte size (`128`/`256`/`512`/`1024`/`2048 B`); 16-bit organization (`ORG = VCC`) stored as contiguous **little-endian `u16` words**, 8-bit as linear bytes (interoperable with LynxSD/GameDrive `.e2p`). Missing saves initialize to `$FF`; short files warn and `$FF`-pad; oversized files warn and refuse silent truncation.
- **Bank-1 NVRAM (8 KiB, e.g., *Eye of the Beholder*, `32 B` pages):** Stored separately from `.e2p`, initialized to `$00` when absent.
- **Confirmed-write protocol (`top-session::persistence`):** Core exposes dirty flags and detached byte slices; only confirmed frames commit to disk. Speculative run-ahead, rewind, and state load never write durable files.

**Named tests (`#396`, `#401`, `#405`, `#407`, `#449`):**
- `lynx_resolver_shared_across_consumers_and_archives` (`#396`, `#405`, `#407`, `#449`): identical resolution from scan, desktop open, headless `top-run`, archive member, and pathless buffer.
- `lynx_resolver_hash_first_and_legacy_header_crosscheck` (`#396`, `#401`): verifies `catalogue.tsv` hit repairs zeroed legacy `.lnx` `$3B..$3F` bytes with `HeaderCatalogueMismatch`, checks all 10 EEPROM modes (bit 7 polarity), and preserves SHA-1/SHA-256 on short virtually-padded test ROMs.
- `lynx_resolver_ambiguity_reported_and_override_wins` (`#396`, `#407`): verifies unlisted `512 KiB` `.lyx` reports `AmbiguousRawGeometry` instead of guessing, explicit override wins, and cancelling desktop dialog keeps the running session.
- `lynx_eeprom_and_nvram_confirmed_persistence_roundtrip` (`#401`, `#405`): full `EWEN -> WRITE -> 100-poll busy -> READ -> ERASE -> EWDS` round-trip for `93C46`–`93C86` (x16/x8) and 8 KiB Bank-1 NVRAM, verifying failed flush, rewind, and speculative writes never corrupt durable files.

---

## 11. ADR-0005 claims matrix, canonical video, and input model

### 11.1 Canonical video vs presentation (D9, `#394`, `#405`, `#407`)

- **Core (`top_bus::av::SourceId::LynxLcd`):** Emits progressive `160×102` timed `PixelCode` spans carrying the **emitted 12-bit `$GBR` colour codes** (`bits 11..8 = G`, `7..4 = B`, `3..0 = R`, resolved from the live palette at each 12-tick pixel transfer, with `PixelCode::SOURCE_BLANK` when Lynx I forced-low `REST` blanks a frame; `DISPCTL.0 = 0` emits pen 0's colour code) and exact line origins / 12-tick dot periods. **`DISPCTL.1` (`FLIP`) stays inside `top-core`** because reverse byte/nibble scan changes DMA read order and pixel timing.
- **Presentation (`top-session`):** RGB888 expansion via a versioned DAC profile (provisional `nibble * 17` until `U-2268` panel colourimetry), optional integer fixed-point LCD ghosting/persistence filter (off by default until `U-2267`; history invalidated on load, rewind, and run-ahead), Lynx II backlight darkness gate (`U-2269`, display light only), display rotation (`None` / `Cw90` / `Ccw90`), integer scaling, and pixel-grid shader. `VID2` and `AUD1` cover canonical streams only and are invariant under every presentation setting.

### 11.2 Input model (`#389`, `#393`, `#405`, `#407`)

- **Core pad levels:** Active-high `$FCB0` `JOYSTICK` (`LEFTHAND = 0` baseline: `Up=$80`, `Down=$40`, `Left=$20`, `Right=$10`, `Opt1=$08`, `Opt2=$04`, `B=$02`, `A=$01`) and `$FCB1` `SWITCHES.0` (`Pause`). Opposite D-pad contacts are preserved (`Up+Down=$C0`, `Left+Right=$30`). Option 2 + Pause is guest input, never a host reset.
- **`LEFTHAND` (`SPRSYS.3`) stays in `top-core`:** Applied when the host pad edge is received (swapping `Up↔Down` and `Left↔Right`, leaving Option/A/B unchanged); toggling `SPRSYS.3` does **not** retroactively rewrite already-latched `JOYSTICK` bits, matching the Suzy spec.
- **Rotation is a session presentation setting; directional remap is input policy:**
  - Display orientation (`None`, `Cw90`, `Ccw90`) is initialized from catalogue/header and user-overridable in `LynxSession` (never mutating core video output).
  - Input policy applies the inverse directional rotation before stamping physical pad levels into `top-core`:
    - `Cw90` (`102×160` portrait): host Up/Down/Left/Right -> physical Left/Right/Down/Up.
    - `Ccw90` (`102×160` portrait): host Up/Down/Left/Right -> physical Right/Left/Up/Down.
  - Opt-in **"Follow the flip"** rotates presentation 180° when the guest sets `DISPCTL.1 = 1` and coordinates with guest `SPRSYS.3` (`LEFTHAND`) so that when the guest already inverted the D-pad via `LEFTHAND = 1`, the input policy **never double-inverts** directions.

### 11.3 ADR-0005 claims matrix and RetroAchievements (`#405`, `#414`, `#446`, `#727`)

Enforce one dispatch-time integrity gate in `LynxSession` and `LynxLinkSession` (qualified per seat in `#410`):

| Class | Lynx features / operations | Integrity claims (`Hardcore`, `Ranked`, `Verify`) |
| --- | --- | --- |
| **Content** | Verified stock `.lnx`/`LNX2`/`.lyx` + verified stock `lynx-boot` SHA-1 | **Admitted** under claim's media allowlist; recorded in identity. |
| **Configuration** | Stock `LynxI` / `LynxII` model (forcing an incompatible model on a model-restricted title refused in `Ranked`/`Verify`), stock cold-seed policy, `LynxLink` seat topology | **Admitted** under claim's configuration rules; recorded in identity. |
| **Final presentation** | RGB DAC profile, integer fixed-point LCD ghosting, pixel grid, scaling, display rotation (`None`/`Cw90`/`Ccw90`) + directional input remap / follow-flip, Lynx II backlight toggle, fixed-60 Hz drop/repeat presenter or VRR | **Admitted** (downstream of `VID2`/`AUD1`, zero core reach). |
| **Informed presentation** | SCB/sprite inspector overlays, collision-buffer viewer, raw audio stems, Mikey/Suzy raster event overlays (`#417`..`#426`) | **Refused** under all claims (requires leaving claims mode). |
| **Machine-altering** | BLL `.o` direct load (`#401`, D8), optional HLE boot (`#446`, D7), `top-cheats` RAM/ROM cheats (`#405`; RAM applied at defined boundary, ROM addressed by physical bank/page/offset), debugger attach or memory/register writes (`#414`+), user `load_state` / rewind / stale mutation handles, overclock or guest speed lock | **Refused** under all claims (`Hardcore`, `Ranked`, `Verify`). |
| **Speculative run-ahead / rollback** | Authorized private driver only on exact same-epoch private slots with staged/suppressed external effects | `Hardcore` run-ahead off pending driver qualification; `Ranked` confirmed rollback only; `Verify` sealed log only. |

**RetroAchievements memory map (`#727`):** `AchievementMemory` exposes Lynx's 64 KiB physical DRAM (`$0000–$FFFF`, bypassing `MAPCTL` hardware/ROM overlays per the published RetroAchievements Atari Lynx memory map convention), sampled exclusively at confirmed cuts.

**Named negative & positive tests (`#401`, `#405`, `#414`, `#446`, `#727`):**
- `lynx_claim_refuses_bll_direct_load` (`#401`, `#405`)
- `lynx_claim_refuses_hle_boot` (`#446`)
- `lynx_claim_refuses_cheats_and_debug_write` (`#405`, `#414`)
- `lynx_claim_refuses_user_load_and_rewind` (`#405`)
- `lynx_claim_refuses_informed_overlays_and_debugger_attach` (`#405`, `#414`)
- `lynx_claim_admits_rotation_ghosting_and_follow_flip` (`#405`)
- `lynx_rotation_and_follow_flip_no_double_invert` (`#405`): verifies `VID2` invariance under rotation and exact D-pad mapping across all four `(DISPCTL.1, LEFTHAND)` combinations.
- `lynx_ra_memory_map_reads_confirmed_dram` (`#727`): verifies `$0000–$FFFF` reads physical DRAM even while `MAPCTL = $00` overlays Suzy/Mikey/boot ROM, and never exposes speculative frames.

---

## 12. Performance contract, zero-cost debug rule, gate matrix, cross-family notes, and open unknowns

### 12.1 Performance contract (`#405`, `#410`)

- **Standalone `System<Lynx>` (`#405`):** A sprite-heavy `top-bench` scenario with canonical video capture and 48 kHz PCM enabled targets **≥ 10× real time on one host thread**, reporting simulated ticks, instruction counts, wall time, and throughput.
- **Linked `System<LynxLink>` (`#410`):** **4 linked seats** must stay within real-time budget (**≥ 1× real time**, targeting ≥ 2×) on one host thread.
- Every Play catch-up or Suzy batching optimization (§3.3) must match `Exact` state hashes, `VID2`, and `AUD1` bit-for-bit.

### 12.2 Zero-cost debug rule and non-generic `LynxSharedObserver` (`#414`..`#443`, D16)

Following [`CONTRIBUTING.md`][contributing]'s release-build (`lto = "fat"`, `codegen-units = 1`) and scheduler-instantiation budget and [`SharedObserver`][shared-observer]:

- **Zero cost on `Play`:** `Play` compiles out all observation hooks — zero dynamic dispatch, zero capture, zero allocation, and **zero added generic `Observer` monomorphizations** on `Play`.
- **Single non-generic `LynxSharedObserver` multiplexer (`#414`):** All Lynx debug tools — 65SC02 debugger (`#415`), SCB chain inspector (`#417`), buffer viewers (`#419`), Mikey panels (`#421`), event viewer and frame budget (`#424`), audio panel (`#426`), memory tools (`#429`), symbols and source-level stepping (`#434`), guest fault/diagnostic detectors (`#437`), and CDL-guided disassembly export (`#440`) — route through **one non-generic `LynxSharedObserver`** in `top-session`, adding at most one stable `Inspect` scheduler instantiation regardless of active collector combinations. Per-feature telemetry stays outside generic scheduler loops.
- **Side-effect-free peeks:** Debug reads of DRAM, Mikey, Suzy, cartridge ROM/RAM, and EEPROM must never advance the `74HC4040` ripple counter, pop `SERDAT`, latch `UNSAFE`, or alter timer arbitration phase.
- **Guest diagnostics (`#437`):** Append Lynx `GuestDiagnosticKind` codes (after existing codes in [`top-bus/src/guest.rs`][guest-bus]) with stable string IDs and report-once bits, derived solely from actual bus outcomes (e.g., Lynx II `MAPCTL` RMW, `CPUSLEEP` without `SDONEACK`, `UNSAFE` Suzy access, one-shot `RESET_DONE` stall, `TXOPEN = 0` ComLynx contention, `$xxFA` palette truncation).
- **Release budget measurement:** Any PR adding `LynxSharedObserver` or `Inspect` paths must confirm MD scheduler symbol counts stay at baseline and report `/usr/bin/time -v` wall time, peak RSS, and scheduler symbol counts if the 10% threshold in `CONTRIBUTING.md` is approached.

**Named tests (`#414`, `#437`):**
- `lynx_play_zero_cost_vs_observer_off` (`#414`): verifies `Play` instruction counts and throughput match the pre-adapter baseline.
- `lynx_observer_on_preserves_canonical_digests` (`#414`): enables all collectors via `LynxSharedObserver` and asserts identical state hashes, `VID2`, and `AUD1` against `Play`.
- `lynx_debug_peek_side_effect_free` (`#414`): peeks `RCART0`, `SERDAT`, `TIM0CNT`, and `SPRSYS` and asserts zero mutation to ripple counter, RX queue, prescaler phase, or `UNSAFE`.
- `lynx_scheduler_instantiation_budget_guard` (`#414`): confirms zero extra `Play` observer instantiations and a single `Inspect` instantiation across collector combinations.

### 12.3 Decision-to-issue gate matrix

Every decision in Sections 1–12 maps to an explicit owning M-LYNX issue and test/gate:

| ADR section / decision | Owning issue(s) | Named test(s) / acceptance gate |
| --- | --- | --- |
| §1.2–1.3 `DomainId::Lynx`, local `LynxTimebase`, cross-crate plumbing | `#389` | `lynx_timebase_rejects_foreign_in_both_orders`, `lynx_domain_codec_roundtrip_and_reject`, `lynx_plumb_preserves_non_lynx_standalone_ids` |
| §2.1–2.3 `M65sc02` / `M65sc02BitOps`, frozen bus contract | `#391` | `lynx_cpu_singlestep_wdc65c02_both_profiles`, `lynx_cpu_hold_reads_writes_and_resumable_receipt`, `lynx_cpu_model_probe_cpu_lnx_test7` |
| §1.4, §2.2, §3.2, §4, §5, §8 Board, Mikey timers/IRQ/sleep, math, frame cut, state, stoppable runner | `#393` | `lynx_board_page_mode_and_timer_arbitration_costs`, `lynx_suzy_math_sign_accumulate_divide_and_unsafe`, `lynx_tie_timer_borrow_and_cpu_reg_access`, `lynx_tie_prescaler_domain_and_slot_order`, `lynx_tie_irq_latch_and_cpu_intrst_intset`, `lynx_cut_predict_standard_50_60_75hz`, `lynx_state_slot_positional_file_roundtrip`, `lynx_state_atomic_rejection_preserves_live_state`, `lynx_cold_power_on_deterministic_seed`, stock-boot `mailbox.lnx` milestone |
| §4, §5, §11.1 LCD DMA, palette timing, `FLIP`, canonical timed colour output | `#394` | `lynx_tie_timer0_borrow_and_timer2_link`, `lynx_tie_lcd_pixel_and_dma_burst`, `lynx_tie_palette_write_and_lcd_pixel`, `lynx_tie_dram_refresh_and_cpu_page_mode`, `lynx_cut_midframe_retime_keeps_target`, `refresh-rate.lnx` / VRAM-vs-palette race oracle fixtures |
| §4, §10 Minimal checked LNX/LYX resolver & cartridge addressing | `#396` | `lynx_tie_cart_sysctl1_strobe_and_rcart_counter`, `lynx_resolver_shared_across_consumers_and_archives`, `lynx_resolver_hash_first_and_legacy_header_crosscheck`, `lynx_resolver_ambiguity_reported_and_override_wins` |
| §3.1, §3.3–3.4, §4 Suzy sprite engine, bus arbitration, bounded batching | `#398` | `lynx_suzy_handshake_sdoneack_and_irq_resleep`, `lynx_suzy_batch_equivalence_and_alias_order`, `lynx_tie_cpusleep_irq_wake_and_suzy_tick`, `lynx_tie_suzy_complete_and_cpusleep_sdoneack`, `lynx_tie_suzy_ram_write_and_lcd_dma_burst`, `sprites1..5.lnx` + commercial gameplay milestone |
| §1.5, §4 Audio channels, odd timer ring, exact rational 48 kHz output | `#400` | `lynx_audio_exact_rational_48khz_long_run`, `lynx_audio_split_restore_partial_sample_invariance`, `lynx_audio_lfsr_integrate_dac_and_stereo_matrix`, `lynx_tie_audio_borrow_and_pcm_closure`, `lynx_cut_stalled_timers_cap_preserves_pcm_and_effects`, `audio.lnx` / `audio2.lnx` |
| §4, §9.2, §10 Full catalogue, EEPROM saves, BLL `.o` registered hack | `#401` | `lynx_tie_eeprom_iodat_and_microwire_clk`, `lynx_bll_validation_rejects_before_mutation`, `lynx_bll_hack_registered_and_refused_under_claims`, `lynx_eeprom_and_nvram_confirmed_persistence_roundtrip`, `mailbox.o` == `mailbox.lnx` |
| §4 Single-console ComLynx UART & local self-echo | `#403` | `lynx_tie_uart_bit_clock_rx_tx_and_cpu_serdat`, `uart.lnx` / `uart2.lnx` / `uart3.lnx`, mid-byte stop/restore |
| §5, §6, §11, §12.1 `LynxSession`, pacing, dynamic `AvInfo::fps`, claims, cheats, headless, bench | `#405` | `lynx_cut_debugger_stop_retains_target_and_prefix`, `lynx_cut_replay_identity_rejects_mismatch`, `lynx_pacing_50_60_75hz_and_midrun_rate_change`, `lynx_pacing_75hz_on_60hz_drop_repeat_and_vrr`, `lynx_av_info_fps_notification_no_core_poll`, all §11.3 claim/rotation tests, `≥ 10×` single-thread `top-bench` |
| §6.2, §9.1, §10, §11 Desktop integration, portrait window, firmware/ambiguity UI | `#407` | Shared resolver + firmware refusal + ambiguity dialog + rotating window + UI taste review |
| §4, §7 `System<LynxLink>` 2-seat ComLynx | `#408` | `lynx_tie_comlynx_wire_snapshot_and_contention`, `lynx_link_reversed_seat_order_invariance`, `lynx_link_wired_and_contention_and_local_echo`, `lynx_link_mixed_baud_and_mixed_refresh_rates`, `lynx_link_mid_byte_stop_and_restore`, `uart4.lnx` |
| §7, §12.1 Scale ComLynx to 8 seats, per-seat saves/claims/focus, 4-seat perf | `#410` | `lynx_link_eight_seat_split_restore_and_isolated_saves`, 4-seat single-thread perf budget |
| §7 ComLynx desktop UI | `#412` | Multi-seat UI seat-layout, audio-focus, and link-session integration checks |
| §12.2 Zero-cost `LynxSharedObserver` & debugger workspace | `#414`..`#443` | `lynx_play_zero_cost_vs_observer_off`, `lynx_observer_on_preserves_canonical_digests`, `lynx_debug_peek_side_effect_free`, `lynx_scheduler_instantiation_budget_guard`, plus per-panel tests (`#415`–`#443`) |
| §9.1, §11.3 Optional HLE boot alternative | `#446` | `lynx_hle_boot_refused_under_claims` + post-boot state digest parity with real boot ROM |
| §10 Per-system libretro core (`tower_lynx`, gated on `#275`) | `#449` | Shared `top_cart::lynx` resolver and `LynxSession` + `#275` libretro checks |
| §7, §12 Optional networked ComLynx & Lynx music editor target | `#452`, `#455` | Reuse `System<LynxLink>` wire snapshot (`#452`) and `top-mikey`/`top-audio::lynx` LFSR stems (`#455`) |
| §11.3 RetroAchievements Lynx memory map | `#727` | `lynx_ra_memory_map_reads_confirmed_dram` |

### 12.4 Cross-family review notes

- **`top-time` / `top-bus` / `top-state`:** Append-only `DomainId::Lynx` and `av::SourceId::LynxLcd` tags must be coordinated at `#389` merge time with parallel epics (M-3DO; `ADR-0025` `DomainId::Gb = 7` and `GbPpu = 7` / `GbApu = 8` are already merged on `origin/main`) so no two families claim the same discriminant. Existing tags `0..=7`, `PinDomain`, `WIRE`, and non-Lynx codecs stay untouched.
- **`top-6502`:** Frozen `bus.rs` protocol is preserved without breaking M-A26 (`M6507`), M-NES (`Rp2a03`/`Rp2a07`), or reserved Sally (`#447`). `M65sc02` and `M65sc02BitOps` are additive monomorphized profiles; existing NMOS vector results must remain 100% unchanged.
- **`top-cart` / `top-content`:** `.o` is admitted ONLY with strict `[$80, $08]` + `"BS93"` header verification so generic object files never false-positive as Lynx media; `catalogue.tsv` and `lynx-boot` SHA-1 checks never alter MD/CD/32X/SMS/GG/NGCD/NGP/A2600/NeoGeo/GB probing.
- **`top-core` / `top-session` / `top-runtime`:** Dynamic `AvInfo::fps` refresh in `top-runtime::driver` operates strictly through `CoreSession::av_info()` and is a no-op for families whose `av_info().fps` is constant. `LynxSharedObserver` is isolated from MD's `SharedObserver` and preserves MD's baseline scheduler instantiation count.
- **`schemas/*.lock` / `standalone_ids.rs`:** Strictly append-only; zero edits to pre-existing family rows.

### 12.5 Open unknowns (`U-2200..U-2269`)

Per [clean-room policy], unknowns record hardware details awaiting silicon/logic-analyzer/optical confirmation and **never block Stage-2 implementation**: the Gearlynx (`29d44b8045`) baseline specified in the Stage-1 `//!` headers is the provisional contract until hardware evidence supersedes it (at which point `behaviour_epoch` bumps and goldens refresh). Slots `U-2223..U-2229` remain free for Stage-2 implementation questions.

| Range | Subsystem | Open hardware questions (see [unknowns index][unknowns]) | Provisional Stage-2 contract |
| --- | --- | --- | --- |
| `U-2200`–`U-2209` | CPU (`top-6502`) | Bit-op revision cutoff (`U-2200`), `$CB`/`$DB` (`U-2201`), NOP/decimal/RMW/index/branch strobes (`U-2202`–`U-2204`), IRQ/BRK phase (`U-2205`), reset pre-vector bus (`U-2206`), page-stream exceptions (`U-2207`), DMA/refresh grant & wake races (`U-2208`–`U-2209`) | Lynx I `M65sc02` / Lynx II `M65sc02BitOps`; `$CB`/`$DB` 1-cycle NOPs; WDC dummy addresses + Gearlynx cycle counts; atomic granted transfers |
| `U-2210`–`U-2222` | Mikey (`top-mikey`) | Prescaler tap phases & 16-tick arbitration (`U-2210`), write-only/unmapped reads (`U-2211`), `CTLB` flags & mid-count writes (`U-2212`–`U-2213`), LCD DMA/`PBKUP`/`DISPCTL` (`U-2214`), palette visibility (`U-2215`), DRAM refresh (`U-2216`), audio cutoff/stereo/LPF/`-$80` (`U-2217`–`U-2218`), UART pipeline/800 µs/turbo/parity (`U-2219`), `CPUSLEEP`/`REST` (`U-2220`), `MAPCTL`/`HREV`/`SYSCTL1` (`U-2221`), same-tick tie order (`U-2222`) | Gearlynx `29d44b8045` baseline and §4 `tie_rev = 1` |
| `U-2230`–`U-2249` | Suzy (`top-suzy`) | Power-up array/aliases (`U-2230`–`U-2231`), `SPRINIT`/legacy depth (`U-2232`), `$xxFA` palette bug (`U-2233`), source EOF truncation (`U-2234`), flip/quadrant/transform/clipping (`U-2235`–`U-2237`), collision/video alias & depository/EVERON (`U-2238`–`U-2239`), sleep/IRQ release (`U-2240`–`U-2241`), SCB/FIFO/DRAM/collision/refresh/DMA overlap timing (`U-2242`–`U-2247`), math hazards (`U-2248`), input/cart guard (`U-2249`) | Gearlynx incremental sprite engine (`LegacySpriteRendering=false`) dual-budget model & §3 contract |
| `U-2250`–`U-2259` | Cartridge & media | Soft power/reset (`U-2250`), `RCART` cost & `SWITCHES.1:2` (`U-2251`), strobe hold & `IODIR.1`/`IODIR.4` (`U-2252`–`U-2253`), `93C56`/`93C76` width & `t_WC` (`U-2254`–`U-2255`), Bank-1 NVRAM/NOR flash (`U-2256`), `LNX2`/SD APIs (`U-2257`), BLL/Epyx headerless post-boot state (`U-2258`), absent No-Intro Aftermarket/Private hashes & title frame rates (`U-2259`) | Gearlynx bus/EEPROM (`100` `IODAT` polls), 8 KiB Bank-1 NVRAM, read-only flash, SD command APIs refused as unsupported, strict BLL `< $FC00` bounds, 141 verified rows in `catalogue.tsv` |
| `U-2260`–`U-2269` | Board I/O, ComLynx & LCD | Opposite pad contacts (`U-2260`), held Pause & strobes (`U-2261`), `LEFTHAND`/live `FLIP` (`U-2262`), overlap contention/break threshold & connector load (`U-2263`–`U-2264`), cold start (`U-2265`), PCB revisions (`U-2266`), optical rise/fall & colourimetry (`U-2267`–`U-2268`), power latch/backlight (`U-2269`) | Active-high pad preserving opposites; Gearlynx `LEFTHAND` & live `FLIP`; wired-AND common snapshot; seeded cold start; provisional linear `nibble * 17` DAC & disabled ghosting |

---

## Alternatives rejected

- **Reusing `DomainId::Md` with a rational epoch instead of `DomainId::Lynx`:** The Lynx crystal (`16,000,000 Hz`) shares no clean integer relationship with Sega's NTSC/PAL master clocks; a dedicated `DomainId::Lynx` gives exact 1-tick crystal scheduling and exact `3 / 1,000` rational 48 kHz audio without epoch conversion overhead.
- **Amending ADR-0005 §2.1 to a detected frame cut (like A2600/GB):** Unlike TIA software VSYNC or GB LCDC power-toggling, Mikey's Timer 0 -> Timer 2 chain is a hardware countdown generator whose next VBlank line-0 edge is directly predictable from register state, with `FIELD_MAX = 400,000` cleanly bounding stopped/stalled timers under standard `frame_cut = 1`.
- **Expanding `top-6502`'s frozen bus trait for Lynx-only internal cycles or mid-cycle grant revocation:** Breaks cross-family freeze guarantees with M-A26, M-NES, M-A52, and M-A78 without silicon evidence demanding it; atomic granted cycles and board-owned `DummyRead` decode satisfy every Stage-1 hardware test.
- **Bulk sprite rendering (`LegacySpriteRendering=true`):** Breaks mid-sprite IRQ wake, LCD DMA bus stealing, and collision/video RAM visibility races; incremental FSM transitions with strictly unobservable span batching (§3.3) preserve accuracy while meeting the ≥ 10× throughput target.
- **Silent guessing on unlisted `512 KiB` `.lyx` images or silent HLE boot fallback:** Silently mis-banked *Alpine Games* dumps or unrequested boot-ROM bypasses violate D6, D7, and ADR-0005 integrity; explicit ambiguity reporting, explicit HLE boot selection, and registered BLL/Epyx hack gates make every assumption visible and auditable.

---

## Review at acceptance (2026-12-24)

Accepted as implemented. The gate issue #388 and 30 of the 31
implementation issues are closed; #446 and the epic #370 stay open. The
numbers and names this record reserves were compared with `main` at
`c7d4a85c1`. The design was not read again line by line. The notes say
where the text and the code differ today; in each of them the code and the
lock file are the later word, and none changes the decision.

1. The numbers are final: `DomainId::Lynx = 9` (the text expected 8 or the
   next free value), `SourceId::LynxLcd = 9`, `GuestCpu::M65SC02 = 5`.
2. `SUZY` and `LXCT` are at version 2 in `schemas/lynx.lock`.
3. There is no `top-audio::lynx`. The mixer is in
   `crates/top-lynx/src/audio.rs` and the stems are in `top-sound-rig`.
4. The direct-load workaround that the text leaves as `HACK-NNNN` is
   HACK-0029.
5. Still open: the optional boot without the boot ROM (#446), the libretro
   core (#275) and the unknowns of §12.5.

[#370]: https://github.com/Tower-of-Power/topemu/issues/370
[M-LYNX plan r2]: https://plans.paulo.dev/p/m-lynx-atari-lynx-138d033b
[ADR-0002]: 0002-timebase-and-scheduling.md
[ADR-0003]: 0003-state-model.md
[ADR-0004]: 0004-cpu-core-form.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0006]: 0006-frontend-core-contract-and-video-backends.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[ADR-0015]: 0015-sms-gg-family.md
[ADR-0016]: 0016-neo-geo-cd-family.md
[ADR-0019]: 0019-neo-geo-pocket-family.md
[ADR-0020]: 0020-atari-2600-family.md
[ADR-0021]: 0021-neo-geo-cartridge-family.md
[ADR-0025]: 0025-game-boy-family.md
[65SC02 CPU spec]: ../../crates/top-6502/src/lib.rs
[6502-bus]: ../../crates/top-6502/src/bus.rs
[Mikey spec]: ../../crates/top-mikey/src/lib.rs
[Suzy spec]: ../../crates/top-suzy/src/lib.rs
[Cartridge hardware spec]: ../../crates/top-cart/src/lynx/cart.rs
[Board I/O spec]: ../../crates/top-core/src/lynx/mod.rs
[Media & catalogue spec]: ../../crates/top-cart/src/lynx/mod.rs
[catalogue.tsv]: ../../crates/top-cart/src/lynx/catalogue.tsv
[Composition]: ../../crates/top-core/src/exec.rs
[top-time]: ../../crates/top-time/src/lib.rs
[observe]: ../../crates/top-bus/src/observe.rs
[guest-bus]: ../../crates/top-bus/src/guest.rs
[snapshot]: ../../crates/top-state/src/snapshot.rs
[grid_tick]: ../../crates/top-audio/src/lib.rs#L484
[firmware]: ../../crates/top-content/src/firmware.rs
[host-api]: ../../crates/top-host-api/src/lib.rs
[pacing]: ../../crates/top-runtime/src/pacing.rs
[driver]: ../../crates/top-runtime/src/driver.rs
[gg-pair]: ../../crates/top-session/src/gg_pair.rs
[shared-observer]: ../../crates/top-session/src/debug/access_observer.rs
[schema-lock]: ../../schemas/
[standalone-ids]: ../../crates/top-core/tests/standalone_ids.rs
[contributing]: ../../CONTRIBUTING.md
[clean-room policy]: ../process/CLEAN-ROOM.md
[hacks]: ../process/HACKS.md
[hack-registry]: ../hacks/REGISTRY.toml
[unknowns]: ../unknowns/INDEX.md
