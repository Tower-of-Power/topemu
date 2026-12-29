<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega System E hardware research

- 2026-12-29 · Sega System E (dual 315-5124 VDP arcade board) · Arcade driver proposal `systeme`
- [Implementation plan and crate reuse audit](plan.md) · [Arcade contract](../../adr/0075-arcade-family.md)
- Clean-room policy: [docs/process/CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). No ROMs, BIOSes, MC-8123 keys, key-generation seeds, or extracted assets are included or reproduced here.

Sega System E (1985–1988) adapts the Sega Mark III / Master System 8-bit architecture for arcade cabinets by pairing a faster Zilog Z80 (nominal **5.3693175 MHz**, half of the **10.738635 MHz** NTSC crystal) with **two Sega 315-5124 VDPs**, **32 KiB of bank-switched VRAM per VDP** (64 KiB total), **two integrated SN76489-class PSGs** (8 channels total), board-level ROM/VRAM banking, arcade cabinet I/O (including analogue steering and NEC µPD4701AC optical-dial interfaces on specific cabinets), and optional **MC-8123** encrypted Z80 modules on protected titles.

## Evidence and limits

Confidence levels follow [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md): `hw-measured`, `official`, `consensus`, `single-source`, and `unknown`.

- **T** citations refer to **TopEmu** at commit [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d) — implementation evidence for existing chip/family contracts, never proof of System E arcade PCB wiring.
- **S** citations refer to Sega's official Mark III / Master System and Game Gear manuals as indexed by `crates/top-vdp/src/sms/mod.rs` (`official` for retail 315-5124 / Mode 4 / PSG behaviour, **inference** when extrapolated to System E).
- **M** citations refer to public descriptions of MAME's `src/mame/sega/segae.cpp` driver and game catalogue (`single-source`). No pinned line span of `segae.cpp` was inspected directly during this study; unverified port numbers, decode masks, per-set hashes, and `317-xxxx` assignments are explicitly marked **unknown** and filed in [`U-6210..U-6229`](#8-known-unknowns) rather than guessed.
- **N**, **V**, **A** citations refer to secondary hardware preservation write-ups listed in [§9](#9-references) (`single-source`).
- No System E PCB, ROM set, key image, or reference emulator was executed for this study.

---

## 1. Board overview and delta vs retail Master System

| Subsystem | Retail NTSC SMS1 / Mark III (`315-5124`) | Sega System E | Delta & evidence basis |
|---|---|---|---|
| Master crystal | 10.738635 MHz (3× NTSC colorburst) | 10.738635 MHz nominal | Same NTSC crystal basis; confirm per PCB revision (**M**, **S**, [U-6210](../../unknowns/U-6210-systeme-clocks-and-wait-states.md)). |
| Main CPU | Z80A @ 3.579545 MHz (master ÷ 3) | Z80 / Z80B @ 5.3693175 MHz (master ÷ 2) | **1.5× faster CPU**, 1:1 with VDP dot rate; confirm Z80 silicon (NMOS vs CMOS) and wait states (**M**, **N**, [U-6210](../../unknowns/U-6210-systeme-clocks-and-wait-states.md)). |
| Security CPU option | None (plain Z80) | Optional **NEC MC-8123** (Z80 core + 8 KiB battery-backed decryption key) | Decrypts fetches by address bits and `/M1` state on protected titles (**V**, **M**, [§5](#5-sega-mc-8123-encryption-vs-plain-z80-sets), [U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md)–[U-6222](../../unknowns/U-6222-systeme-mc8123-media-identity.md)). |
| Video chips | 1× Sega **315-5124** | **2× Sega 315-5124** (Front and Back) | Independent Mode 4 tile/sprite engines locked in sync; overlaid via transparency mux (**N**, **M**, [§3](#3-dual-315-5124-vdps-layer-mixing-and-sync)). |
| VRAM | 16 KiB per VDP | **32 KiB per VDP** (64 KiB total; two 16 KiB banks each) | Each 315-5124 still sees 16 KiB at a time; board bankswitching assigns display vs CPU bank (**N**, **M**, [U-6211](../../unknowns/U-6211-systeme-banking-port-map.md), [U-6212](../../unknowns/U-6212-systeme-vram-bank-contention.md)). |
| CRAM / palette | 32 entries, 6-bit RGB222 (32 simultaneous) | 2× 32 entries, 6-bit RGB222 (up to 64 simultaneous) | Separate CRAM inside each 315-5124; shared 64-colour RGB222 master space (**N**, **S**, [U-6217](../../unknowns/U-6217-systeme-rgb-dac-levels.md)). |
| Audio | 1× integrated SN76489-class PSG (3 tone + 1 noise) | **2× integrated SN76489-class PSG** (6 tone + 2 noise = 8 channels) | One PSG inside each 315-5124; analogue summing and port routing are board-specific (**N**, **M**, [§4](#4-dual-sn76489-psg-audio), [U-6218](../../unknowns/U-6218-systeme-psg-port-routing.md), [U-6219](../../unknowns/U-6219-systeme-psg-analog-mix.md)). |
| Work RAM | 8 KiB (`$C000–$DFFF`, mirrored `$E000–$FFFF`) | 8 KiB main WRAM (+ unused VRAM bank double-buffering) | Banked-out 16 KiB VRAM halves can hold CPU data when not displayed (**N**, **M**, [U-6211](../../unknowns/U-6211-systeme-banking-port-map.md)). |
| ROM mapping | Cartridge mapper (`$FFFC–$FFFF` strobes + `$3E` control) | Board-level I/O bankswitching register(s) | No retail `$3E` slot enable or cartridge `$FFFC–$FFFF` RAM-shadow strobe assumed (**M**, [§2](#2-clocks-timing-and-memory--banking-architecture), [U-6211](../../unknowns/U-6211-systeme-banking-port-map.md)). |
| Inputs | 2× DE-9 gamepads, Pause NMI | Arcade harness (pre-JAMMA multi-pin / JAMMA adapter), 2× 8-bit DIP banks, coin/service/test, optional analogue steering/brake or µPD4701AC dial | Cabinet-specific I/O hardware (**N**, **M**, [§6](#6-cabinet-inputs-dip-switches-and-specialized-controls), [U-6223](../../unknowns/U-6223-systeme-harness-io-map.md)–[U-6226](../../unknowns/U-6226-systeme-per-set-controls-dips.md)). |
| Video output | 256×192, 60 Hz RGB / composite (342×262) | 256×192, ~59.92 Hz RGB arcade monitor (`Rot0`, `Rot90`, or `Rot270`) | Orientation depends on cabinet (**M**, [U-6226](../../unknowns/U-6226-systeme-per-set-controls-dips.md)). |

Note on PCB naming: Sega used `171-` prefixes for bare PCBs and `834-` prefixes for assembled game/kit IDs (for example `834-5803` is reported for *Riddle of Pythagoras* in arcade-history listings, **A**). Exact mainboard PCB part numbers and population deltas across revisions remain to be confirmed from PCB photos and schematics ([U-6223](../../unknowns/U-6223-systeme-harness-io-map.md)).

---

## 2. Clocks, timing, and memory / banking architecture

### 2.1 Verified clock arithmetic

Derived from the nominal NTSC **10,738,635 Hz** crystal (`3 × 3,579,545 Hz` NTSC subcarrier, **S**, **T1**):

| Signal | Formula | Exact frequency | Ticks on `10,738,635 Hz` grid | Ratio vs retail SMS |
|---|---|---:|---:|---|
| Master crystal | `XTAL` | `10,738,635 Hz` | `1` tick | 1× |
| Z80 CPU (`T-state`) | `XTAL / 2` | `5,369,317.5 Hz` | `2` ticks | **1.5×** (SMS is `XTAL / 3`) |
| 315-5124 VDP dot | `XTAL / 2` | `5,369,317.5 Hz` | `2` ticks | 1× (SMS is `XTAL / 2`) |
| 315-5124 PSG input | `XTAL / 3` | `3,579,545 Hz` | `3` ticks | 1× (if derived from `XTAL / 3`; [U-6210](../../unknowns/U-6210-systeme-clocks-and-wait-states.md)) |
| PSG channel visit | `XTAL / 48` | `223,721.5625 Hz` | `48` ticks | 1× (`16` inputs per visit) |
| Scanline | `342 dots` | `15,699.75877... Hz` | `684` ticks (`342` Z80 T) | 1.5× more CPU T/line (SMS is `228` T/line) |
| Field (NTSC 192) | `342 × 262 = 89,604 dots` | `59.922743 Hz` (`10,738,635 / 179,208`) | `179,208` ticks (`89,604` Z80 T) | 1.5× more CPU T/field |

Notice two important architectural properties:
1. **Exact integer ticks:** On a `ClockRatio::new(10_738_635, 1)` grid (`DomainId::Arcade = 28`), Z80 T-states (`2`), VDP dots (`2`), and PSG input clocks (`3`) are all **exact integers**. For 48 kHz canonical output, `gcd(10_738_635, 48_000) = 15`, so `10_738_635 / 48_000 = 715_909 / 3_200` ticks per sample (use a rational accumulator matching `top-arcade-frogger` — or the exact LCM grid `34_363_632_000 Hz`, where `1` PCM frame = `715_909` ticks; see [plan.md §4](plan.md#4-time-grid-scheduling-and-savestate-identity)).
2. **Comparison to `top-vdp` / `top-time` MD grid:** TopEmu's Mega Drive NTSC grid is `3 × 53_693_175 = 161_079_525 Hz = 15 × 10_738_635 Hz`, so `top-vdp`'s `DOT_TICKS = 30` equals `15 × 2` master crystal ticks (**T1**, **T2**).

**Open timing questions:** Secondary references occasionally quote differing clocks (e.g., an 8 MHz Z80B rating or non-NTSC crystal rates like 10.24 MHz). Confirm whether *every* System E PCB revision uses `XTAL = 10.738635 MHz`, whether Z80 accesses incur wait states on VRAM/ROM/I/O, and whether the PSG input divider inside the 315-5124 is fixed at `÷3` on System E ([U-6210](../../unknowns/U-6210-systeme-clocks-and-wait-states.md)).

### 2.2 Memory map and banking registers

Unlike retail Master System (where a cartridge contains its own Sega mapper responding to writes at `$FFFC–$FFFF` and `$3E` controls BIOS/cart/card/WRAM enables), System E integrates board-level ROM and VRAM banking (**N**, **M**):

- **Z80 program space (`$0000–$FFFF`):** Fixed base ROM window(s) plus switchable ROM page window(s) (16 KiB / 32 KiB granularity varies from retail mapper), main work RAM (8 KiB at `$C000–$DFFF` mirrored or bank-coupled), and banked-out VRAM pages accessible as extra CPU storage (**N**, **M**).
- **VRAM banking:** Each 315-5124 addresses `16 KiB` (`$0000–$3FFF`). System E fits **32 KiB per VDP** (two 16 KiB halves per chip = 64 KiB total). Bank control latches select which 16 KiB half feeds each VDP's display pipeline and which 16 KiB half receives CPU port `$BE`/`$BF` accesses — permitting double-buffered graphics updates or using the inactive half as extra work RAM (**N**, **M**).
- **I/O port space (`$00–$FF`):** Retains the canonical 315-5124 data/control (`$BE`/`$BF`) and counter/PSG (`$7E`/`$7F`) addresses, while replacing retail SMS `$3E`/`$3F`/`$DC`/`$DD` semantics with arcade board banking, Front/Back VDP routing, cabinet inputs, DIP banks, and peripheral latches.

Because this study did not inspect a pinned copy of `src/mame/sega/segae.cpp` or original PCB schematics, exact port addresses, decode masks, bank bitfields, reset latch values, mid-frame swap timing, and unclaimed read behaviour are **not guessed here** — they are tracked in [U-6211](../../unknowns/U-6211-systeme-banking-port-map.md), [U-6212](../../unknowns/U-6212-systeme-vram-bank-contention.md), and [U-6213](../../unknowns/U-6213-systeme-open-bus-and-reset.md).

---

## 3. Dual 315-5124 VDPs, layer mixing, and sync

### 3.1 Single-chip 315-5124 behaviour (inherited from `top-vdp`)

Both VDPs are Sega **315-5124** (SMS1 / Mark III revision, **S**, **T2**). Key 315-5124 specifics that differ from the later SMS2 `315-5246` and already live in `crates/top-vdp/src/sms/`:

1. **Height cap:** Extended 224/240 modes are unavailable; the counter retains 192-line NTSC (262-line total) timing even if M3/M2/M1 request taller modes (**T2** `raster.rs:429–431`, `hw-measured` on SMS1).
2. **Legacy address-mask bits:** `R2.D0` gates A10 of the name-table fetch; `R3` and `R4` gate tile-number bits on planes 0–1 and 2–3 respectively (`single-source`, tracked as U-0408); `R5.D0` gates A7 of sprite X/pattern fetch; `R6.D1–0` gate sprite pattern bits 7–6 (**T2** `mod.rs:28–31`, `render.rs:587–598, 641–664`).
3. **Sprite zoom (`R1.D0`):** Vertical doubling applies to all selected sprites; horizontal doubling for N = 1..8 sprites is disputed on 315-5124 (U-0410, **T2** `render.rs:649–653`).
4. **Line IRQ window:** `top-vdp` clocks the SMS1 line counter on lines `0..=191` and reloads without request on `192..=261` (U-0401, **T2** `raster.rs:369–372`).
5. **Mode 4 layer priority inside one chip:** Each pixel comes from either backdrop (`R7` → `CRAM[$10 + R7[3:0]]`), background tile (palette 0 or 1, 4 bpp, with per-tile priority bit D12), or sprite (palette 1, pixel index 0 transparent). A tile pixel with D12 = 1 and colour index ≠ 0 overrides sprites (**S**, **T2** `render.rs:607–624`).

### 3.2 Front / back compositing and transparency

System E has **no** dedicated multi-plane priority controller analogous to the PC Engine SuperGrafx VPC (**N**). Instead, the two 315-5124 RGB outputs feed a simple overlay multiplexer:

- One chip is designated the **Front** (top / overlay) VDP, the other the **Back** (bottom / underlay) VDP (**N**, **M**).
- Wherever the Front VDP outputs a transparent pixel (background colour / palette index 0), the Back VDP pixel shows through; otherwise the Front VDP pixel wins (**N**).
- **Critical hardware ambiguity ([U-6214](../../unknowns/U-6214-systeme-vdp-transparency-mix.md)):** Because the external RGB pins of a 315-5124 do **not** emit a digital palette-index or alpha bit, the board must either compare the Front chip's RGB output / `/YS` (if pinned out) against a transparency key, or rely on a specific chip pin. Exact behaviour for:
  - BG palette-0 entry 0 vs BG palette-1 entry 0 vs R7 backdrop colour,
  - R1.D6 display-disabled blanking,
  - R0.D5 left-8-pixel column mask,
  - overscan / border lines (lines 192..261),
  - and whether both chips share identical colour-tap DAC curves (notably the SMS1 elevated first nonzero blue tap documented in **T2** `render.rs:28`)
  must be settled in [U-6214](../../unknowns/U-6214-systeme-vdp-transparency-mix.md) and [U-6217](../../unknowns/U-6217-systeme-rgb-dac-levels.md).

### 3.3 Shared sync and interrupts

- **Sync lockstep:** Both 315-5124 chips share the master clock and reset line so their 342 × 262 rasters stay aligned (**N**). How H/V sync is enforced (external sync pin `R0.D0` master/slave vs pure reset/clock phase lock) and whether any fixed dot skew exists between Front and Back VDPs are tracked in [U-6215](../../unknowns/U-6215-systeme-vdp-sync-lockstep.md).
- **IRQ routing:** Whether both VDPs' active-low `/INT` outputs wire-AND onto the Z80 `/INT` line, only one VDP drives `/INT`, or a board latch masks one source is tracked in [U-6216](../../unknowns/U-6216-systeme-vdp-irq-wiring.md).

---

## 4. Dual SN76489 PSG audio

Each 315-5124 integrates one **Sega-variant SN76489 PSG** (3 square-wave tone channels + 1 noise channel, period 0 acting as 1, 16-stage LFSR with right-shift white taps 0 and 3, **S**, **T3** `lib.rs:254–290`). With two 315-5124 chips fitted, System E provides **8 total sound channels** (6 tone + 2 noise, **N**).

- **Digital core:** Matches `Variant::SegaVdp` in `top-psg` (`crates/top-psg/src/lib.rs`).
- **Port routing ([U-6218](../../unknowns/U-6218-systeme-psg-port-routing.md)):** Exact Z80 I/O addresses and decode masks routing writes to Front PSG vs Back PSG (independent port addresses vs bank-register selection sharing `$7E/$7F`), plus write-timing / READY impact at 5.369 MHz.
- **Analogue mixing ([U-6219](../../unknowns/U-6219-systeme-psg-analog-mix.md)):** Mono summing vs dual-channel stereo wiring, relative gain balance between Front and Back PSG `SOUND` pins, DC blocking, and cabinet amplifier filter response.

---

## 5. Sega MC-8123 encryption vs plain Z80 sets

Some System E titles replace the socketed plain Z80 with Sega's custom **NEC MC-8123** security CPU module (**V**, **M**).

### 5.1 Observable MC-8123 architecture (no keys or tables)

From **V** (`single-source`, public hardware preservation write-up):

- The MC-8123 houses a **Z80 core**, custom combinational decryption logic, and **8 KiB (8,192 bytes) of battery-backed key RAM**.
- On every bus fetch/read intercepted by the module, **12 address bits plus the `/M1` cycle indicator** (opcode fetch vs data read) select one byte from the 8 KiB key.
- That key byte specifies the bit/byte transform applied to the raw fetched byte before it enters the Z80 core.
- **Clean-room boundary:** This research document specifies only the observable bus contract. No MC-8123 keys, permutation tables, LCG seeds, or decryption routines are committed or reproduced in this repository. Under ADR-0075 §3, any future driver keeps socket ROMs immutable in `RegionId::MainCpu` and represents key material strictly via hash-verified external region declarations (`RegionId::Key`) or user-supplied key regions ([U-6222](../../unknowns/U-6222-systeme-mc8123-media-identity.md)).

### 5.2 System E catalogue: MC-8123 vs plain Z80

The table below tracks the nine primary System E titles named in scope. Status marked *pending pinned `segae.cpp` audit* must be verified directly against a pinned `mamedev/mame` revision (and PCB photos) before populating `crates/top-arcade/src/romset/systeme.rs` ([U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md)):

| MAME set | Title | CPU class (per brief / **M**) | Sega part ID (cited) | Controls (reported) | Verification status |
|---|---|---|---|---|---|
| `fantzn2` | *Fantasy Zone II: The Tears of Opa-Opa* | MC-8123 encrypted Z80 | `317-0057` (**M**) | Digital joystick + buttons | Verify exact clone/parent, hashes & encryption boundary ([U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md)) |
| `opaopa` | *Opa Opa* | MC-8123 encrypted Z80 | `317-0042` (**M**) | Digital joystick + buttons | Verify exact clone/parent, hashes & encryption boundary ([U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md)) |
| `tetrisse` | *Tetris* (System E) | MC-8123 encrypted Z80 (per brief) | unverified | Digital joystick + buttons | **Conflicting secondary claims** (some summaries imply plain Z80); verify pinned `segae.cpp` ([U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md)) |
| `astrofl` | *Astro Flash* (JP) | MC-8123 encrypted Z80 (per brief) | unverified | Digital joystick + buttons | Confirm JP *Astro Flash* vs export *Transformer* encryption delta ([U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md)) |
| `ridleofp` | *Riddle of Pythagoras* | MC-8123 encrypted Z80 (per brief) | `834-5803` (**A**) | Optical dial/spinner (`µPD4701AC`) + buttons | Confirm encryption status & exact `317-xxxx` key ID ([U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md), [U-6225](../../unknowns/U-6225-systeme-upd4701-dial.md)) |
| `hangonjr` | *Hang-On Jr.* | Plain Z80 | unverified | Analogue steering pot + brake | Verify exact PCB harness & ADC wiring ([U-6224](../../unknowns/U-6224-systeme-hangonjr-analog.md)) |
| `transfrm` | *Transformer* | Plain Z80 | unverified | Digital joystick + buttons | Confirm relationship to `astrofl` (**M**) ([U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md), [U-6226](../../unknowns/U-6226-systeme-per-set-controls-dips.md)) |
| `slapshtr` | *Slap Shooter* | Plain Z80 | unverified | Verify digital vs analogue | Confirm orientation & control kit ([U-6226](../../unknowns/U-6226-systeme-per-set-controls-dips.md)) |
| `megumi` | *Megumi Rescue* | Plain Z80 | unverified | Optical dial/spinner (`µPD4701AC`) + buttons | Confirm unreleased/location-test set status, orientation & dial wiring ([U-6225](../../unknowns/U-6225-systeme-upd4701-dial.md), [U-6226](../../unknowns/U-6226-systeme-per-set-controls-dips.md)) |

---

## 6. Cabinet inputs, DIP switches, and specialized controls

1. **Cabinet wiring:** Early System E cabinets (*Hang-On Jr.* etc.) predate strict JAMMA standardization and use Sega multi-pin connectors; later kits or conversions adapt them to JAMMA (**N**). Exact edge/connector pinouts and active polarity across board revisions belong in [U-6223](../../unknowns/U-6223-systeme-harness-io-map.md).
2. **Digital panel & system switches:** Standard games expose 4-way/8-way joystick directions, action buttons, Player 1/2 Start, Coin 1/2, Service, and Test switches (**M**, **N**).
3. **DIP switches:** Two 8-bit DIP banks configure coinage, lives, difficulty, bonus thresholds, cabinet mode (upright/table where supported), and test mode (**M**). Exact bit definitions vary per game and must be authored from pinned specs/manuals ([U-6226](../../unknowns/U-6226-systeme-per-set-controls-dips.md)).
4. **Analogue steering & brake (*Hang-On Jr.*):** Uses handlebar potentiometer steering and brake controls instead of a digital joystick (**M**, **N**). ADC resolution, sampling trigger, calibration, and port readback are tracked in [U-6224](../../unknowns/U-6224-systeme-hangonjr-analog.md).
5. **Quadrature optical dial / spinner (*Riddle of Pythagoras*, *Megumi Rescue*):** Uses an **NEC µPD4701AC** quadrature decoder/counter IC attached to the Z80 bus (**N**, `single-source`). Chip-select ports, counter bit width, reset/latch strobe, X/Y assignment, and counts per revolution are tracked in [U-6225](../../unknowns/U-6225-systeme-upd4701-dial.md).

---

## 7. Behaviour and quirks

1. **1.5× CPU clock relative to retail SMS:** With `Z80 = XTAL/2` and `dot = XTAL/2`, every scanline carries **342 Z80 T-states** (vs 228 on retail NTSC SMS). Loops calibrated for retail SMS dot-to-T ratios (2:3) run differently on System E (1:1).
2. **Per-VDP VRAM double-buffering:** Unused 16 KiB halves of each VDP's 32 KiB VRAM can serve either as an off-screen display buffer swapped via bank register or as general-purpose Z80 scratch memory (**N**).
3. **No single-VDP priority register:** Layering between Front and Back VDPs depends purely on transparency muxing at the output stage rather than per-tile priority bits across chips (**N**). Per-tile priority (`D12`) still resolves sprites *within* each individual 315-5124.
4. **Separate palettes, shared 64-colour space:** Each chip holds its own 32-byte RGB222 CRAM, doubling simultaneous on-screen colours from 32 to 64 without expanding bit depth beyond 2 bits per channel (**N**).
5. **MC-8123 transparency to `top-z80`:** Bus-cycle decryption sits strictly between the Z80's fetch/read pins and program ROM, keyed by address bits and `/M1` (`CycleKind::Fetch` vs `CycleKind::Read`). Any internal timing delta or wait state on MC-8123 modules is tracked in [U-6221](../../unknowns/U-6221-systeme-mc8123-timing.md).

---

## 8. Known unknowns

All System E unknowns live in reserved range **`U-6210..U-6229`** (`arcade` tag, [RANGES.md](../../unknowns/RANGES.md)). Spares `U-6227..U-6229` remain free for Stage 2 implementation questions.

- **Board, clocks and banking (`U-6210..U-6213`)**
  - [U-6210](../../unknowns/U-6210-systeme-clocks-and-wait-states.md) — Master clock divider, Z80 wait states, and PSG input clock ratio.
  - [U-6211](../../unknowns/U-6211-systeme-banking-port-map.md) — ROM and VRAM bankswitching port map, decode masks, and reset latch state.
  - [U-6212](../../unknowns/U-6212-systeme-vram-bank-contention.md) — Mid-frame VRAM bank swap visibility and inactive-bank access contention.
  - [U-6213](../../unknowns/U-6213-systeme-open-bus-and-reset.md) — Unclaimed memory/I/O readback and `/RESET` / `/BUSREQ` fan-out.
- **Dual 315-5124 video, sync and IRQs (`U-6214..U-6217`)**
  - [U-6214](../../unknowns/U-6214-systeme-vdp-transparency-mix.md) — Front/back 315-5124 transparency and priority mixing rule.
  - [U-6215](../../unknowns/U-6215-systeme-vdp-sync-lockstep.md) — Dual 315-5124 H/V sync lockstep and `R0.D0` external sync wiring.
  - [U-6216](../../unknowns/U-6216-systeme-vdp-irq-wiring.md) — Dual VDP `/INT` wiring, masking, and status acknowledgement semantics.
  - [U-6217](../../unknowns/U-6217-systeme-rgb-dac-levels.md) — System E RGB222 DAC levels and SMS1 blue-tap applicability.
- **Dual PSG audio (`U-6218..U-6219`)**
  - [U-6218](../../unknowns/U-6218-systeme-psg-port-routing.md) — Dual PSG port decode, chip-select routing, and write timing.
  - [U-6219](../../unknowns/U-6219-systeme-psg-analog-mix.md) — Dual SN76489 analogue summing, gain balance, and filtering.
- **MC-8123 protection (`U-6220..U-6222`)**
  - [U-6220](../../unknowns/U-6220-systeme-mc8123-catalogue.md) — Per-set MC-8123 deployment, `317-xxxx` IDs, and parent/clone status.
  - [U-6221](../../unknowns/U-6221-systeme-mc8123-timing.md) — MC-8123 `/M1`/data classification, covered address range, and wait states.
  - [U-6222](../../unknowns/U-6222-systeme-mc8123-media-identity.md) — Immutable ROM vs key-region representation under ADR-0075.
- **Controls, cabinets and DIPs (`U-6223..U-6226`)**
  - [U-6223](../../unknowns/U-6223-systeme-harness-io-map.md) — Harness pinouts, PCB revisions, and digital/DIP/coin I/O port map.
  - [U-6224](../../unknowns/U-6224-systeme-hangonjr-analog.md) — *Hang-On Jr.* analogue steering potentiometer and brake ADC interface.
  - [U-6225](../../unknowns/U-6225-systeme-upd4701-dial.md) — *Riddle of Pythagoras* and *Megumi Rescue* NEC µPD4701AC dial wiring.
  - [U-6226](../../unknowns/U-6226-systeme-per-set-controls-dips.md) — Per-set control kits, screen orientations, and DIP switch bank definitions.

Shared 315-5124, Z80, and PSG unknowns stay in their existing chip specs (`U-0400..U-0410`, `U-0130..U-0136`, `U-0098`, `U-0240`, `U-0290`).

---

## 9. References

- **S** — Sega official manuals as indexed in `crates/top-vdp/src/sms/mod.rs` (*Software Reference Manual for Sega Mark III / Master System*, *Game Gear Hardware Reference Manual* Rev. 1) and Texas Instruments *TMS9918A/9928A/9929A* / *SN76489AN* datasheets (`official` for retail chip semantics; **inference** for System E).
- **M** — MAME contributors, `src/mame/sega/segae.cpp` and `src/devices/video/315_5124.cpp` (secondary/search-verified summary only; pinned revision inspection required before coding, `single-source`).
- **N** — Nicole Express, *The Sega System E: The Master System Supergrafx* and companion System E / µPD4701AC articles (`single-source`, secondary hardware write-up).
- **V** — Vastheman / preservation write-up on Sega / NEC MC-8123 module architecture (8 KiB battery-backed RAM key indexed by 12 address bits + `/M1` state; `single-source`).
- **A** — Arcade-History / Games Database listings for System E `834-` / `317-` identifiers (`single-source`, secondary).
- **T** — TopEmu source tree at [`2e19e69f4257be9a15838d8b08dcaac3ed11185d`](https://github.com/Tower-of-Power/topemu/tree/2e19e69f4257be9a15838d8b08dcaac3ed11185d) (implementation audit only):
  - **T1** `crates/top-time/src/lib.rs:28–42, 114–116` (`MCLK_TICKS`, `Z80_TICKS = 45`, `md_ticks_per_second`, `DomainId::Arcade = 28`), `crates/top-time/src/arcade.rs:1–68` (`ClockRatio`, `ArcadeTimebase`).
  - **T2** `crates/top-vdp/Cargo.toml:1–23`, `crates/top-vdp/src/sms/mod.rs:1–45, 251–665`, `crates/top-vdp/src/sms/ports.rs:1–184`, `crates/top-vdp/src/sms/raster.rs:146–450`, `crates/top-vdp/src/sms/render.rs:28, 580–680, 800–1020`.
  - **T3** `crates/top-psg/Cargo.toml:1–22`, `crates/top-psg/src/lib.rs:193–290, 965–990, 1150–1185`.
  - **T4** `crates/top-z80/Cargo.toml:1–21`, `crates/top-z80/src/lib.rs:1–60`, `crates/top-z80/src/state.rs:1–120`, `crates/top-core/src/cpu_identity.rs:1–45`.
  - **T5** `crates/top-sms/Cargo.toml:1–28`, `crates/top-sms/src/board.rs:1–484`, `crates/top-sms/src/decode.rs:1–324`, `crates/top-sms/src/audio.rs:1–200`, `crates/top-sms/src/output.rs:1–103`.
  - **T6** `crates/top-arcade/Cargo.toml:1–20`, `crates/top-arcade/src/driver.rs:1–154`, `crates/top-arcade/src/cabinet.rs:1–128`, `crates/top-arcade/src/nvram.rs:1–18`, `crates/top-arcade/src/romset.rs:1–160`, `crates/top-arcade/src/video.rs:1–32`.
  - **T7** `crates/top-arcade-frogger/Cargo.toml:1–22`, `crates/top-arcade-frogger/src/lib.rs:1–120`.
  - **T8** `crates/top-machine-arcade/Cargo.toml:1–28`, `crates/top-machine-arcade/src/drivers/mod.rs:1–248`, `crates/top-machine-arcade/src/run.rs:1–200`, `crates/top-machine-arcade/src/state.rs:1–200`.
  - **T9** `crates/top-session/src/arcade/mod.rs:1–380`, `crates/top-session/src/arcade/devices.rs:1–120`, `crates/top-runtime/src/family/arcade.rs:1–160`, `crates/top-systems/tests/standalone_ids/arcade.rs:1–120`.
