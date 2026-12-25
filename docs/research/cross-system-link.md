<!-- SPDX-License-Identifier: MPL-2.0 -->
# Cross-system link sessions (NGP–Dreamcast, GBA–GameCube, SGB)

- **Date:** 2026-12-25
- **Tracking:** GitHub [#1199](https://github.com/Tower-of-Power/topemu/issues/1199)
- **Status:** research note and decision draft for the architecture guardian (not an ADR; no implementation changes)
- **Policy:** [CLEAN-ROOM.md](../process/CLEAN-ROOM.md). Written in our own words with numbered citations and confidence levels (`hw-measured`, `official`, `consensus`, `single-source`, `unknown`). No emulator source was copied. No ROM, BIOS, disc image, or dump was used. No commercial game titles are named in this note.

## 0. Current status against issue #1199

Several statements in issue #1199 (opened 2026-12-19) have changed on `main`:

| Item in #1199 | Status on this branch | Evidence |
| --- | --- | --- |
| NGP–Dreamcast link research | Partly done; **Dreamcast paused by owner** | [ngp-dreamcast-link.md](ngp-dreamcast-link.md) (#311), [U-1320](../unknowns/U-1320-ngp-inputs.md), and [U-3402](../unknowns/U-3402-ngp-dc-scif-gap-and-baud.md) |
| NGP black-box serial endpoint (#1194) | Still open | `crates/top-core/src/ngp/mcu/serial.rs:2-3` is disconnected TX-only, CTS0 provisionally high |
| Dreamcast core prerequisite ("no Dreamcast plan today") | **Out of date (and paused)** | [ADR-0060](../adr/0060-dreamcast-family.md) accepted 2026-12-24 (`DomainId::Dc = 23`, 402.192 GHz); `crates/top-sh7750/src/scif.rs`, `crates/top-dc`, and `crates/top-machine-dc` exist; [dc/plan.md](dc/plan.md) lists D19, G10, `SH4-20`, `BRD-09`, `LINK-01`, `LINK-02`. However, `top-dc` and `top-machine-dc` do **not** wire `Scif` onto the board yet (`BRD-09` pending), and Dreamcast work is currently **paused by the owner**. |
| GBA–GameCube link research | Missing (covered here) | `crates/top-gba/src/sio.rs` specifies JOY Bus commands and registers; [U-2679](../unknowns/U-2679-gba-sio-uart-joybus.md) covers pulse/IRQ edges; [U-3401](../unknowns/U-3401-dol011-circuit-and-si-timeout.md) tracks the cable circuit and SI timeout. No GameCube core or plan exists. |
| Super Game Boy (#820) | Checked (single-machine containment, not a bench cable) | `crates/top-core/src/gb/sgb.rs` specifies SGB1 and SGB2 as ICD2 inside one SNES machine (ADR-0041 scope). SGB2's *external* link port is a normal same-rate Game Boy connector. |
| Multi-machine bench (ADR-0040) | Implemented for unlinked seats + equal-rate cables | `crates/top-workbench` and `crates/top-runtime/src/bench/`. Unequal-rate cables are refused by rule T5 (`CableError::UnequalClocks`). |
| Desktop two-screen & locked-time UI | Implemented for unlinked pairs | `apps/top-app/src/desktop/locked.rs` runs two unlinked seats with hold/release, rewind, slots, and balance control; no cable mounting yet. |
| Device routing beyond pads (ADR-0065 §7) | Steps 1–4 and 7 on `main`; step 8 (bench player routing) still pending | `crates/top-workbench/src/router.rs:14-49` still routes 16-bit `Pad` buttons only; `crates/top-runtime/src/bench/input.rs:248` passes no picture to light probes. |

---

## 1. Real cross-system cables and adapters

Confidence levels follow [CLEAN-ROOM.md](../process/CLEAN-ROOM.md). Claims that have not been settled are recorded in `docs/unknowns/` (existing entries `U-1320`, `U-2679`, `U-2072`..`U-2075`, plus the two open hardware questions listed in §4).

### 1.1 Neo Geo Pocket Color ↔ Dreamcast (`NEOP-22020`)

Detailed product, catalog, and capture history already live in [ngp-dreamcast-link.md](ngp-dreamcast-link.md). Summary of wire-level facts:

- **What travels on the wire**
  - Handheld side (Ext. connector on TMP95C061 SIO0): asynchronous UART **TX, RX, RTS, CTS**, plus the link-sense line (`$B1.2`) [1][2]. Nominal framing is **19,200 bit/s, 8 data bits, no parity, 1 stop bit (8N1)** (`official` [1]).
  - Console side (rear serial jack on SH7750 SCIF): **3.3 V CMOS** asynchronous serial with RTS/CTS (`single-source` [3]).
  - Mid-cable box: contains a small PCB with discrete line drivers, resistors, transistors, and a diode (`single-source` [3], firsthand teardown). Whether those drivers buffer, invert, or translate voltage levels, and the exact pinouts and `$B1.2` sense level, remain `unknown` ([U-1320](../unknowns/U-1320-ngp-inputs.md)).
  - Logical framing (inferred from a 2026 emulator capture of two retail handheld-to-console fighter exchanges): short `0xFF`-delimited records with no interior `0xFF`, distinct from the `0xF0`–`0xFF` byte classes used by the two-Pocket lead (`single-source` [4]). No public capture covers the remaining paired releases.
- **Who is clock master**
  - **Neither side supplies a shift clock on the wire.** Asynchronous 8N1 UART: each endpoint derives its bit period from its own crystal oscillator and resynchronises on every start-bit falling edge (`official` [1][5]).
  - Flow control is peer-to-peer via active-low **RTS/CTS** in SNK's BIOS contract (`official` [1]); whether retail Dreamcast menus assert/check CTS2/RTS2 (`SCFCR2.MCE`) is `unknown` ([U-1320](../unknowns/U-1320-ngp-inputs.md)).
- **Timing tolerances**
  - Nominal handheld clock: TMP95C061 `fc = 6.144 MHz` (`NgpTimebase`: 2 ticks per `fc`, `12,288,000` ticks/s, `crates/top-time/src/lib.rs:778-790`). At 320 `fc` periods per bit: exact **19,200.00 bit/s** (52.08 µs/bit, 520.83 µs per 10-bit 8N1 frame) [1][2]. Note SNK's manual states serial speed depends on clock gear without publishing the table (`official` [1]; tracked in [U-1320](../unknowns/U-1320-ngp-inputs.md)).
  - Dreamcast SCIF clock (`DcTimebase::MODULE_CLOCK = 49,875,000 Hz`, `8,064` ticks of `402,192,000,000` ticks/s, `crates/top-time/src/dc.rs:23-26`, [ADR-0060](../adr/0060-dreamcast-family.md)):
    - SH7750 asynchronous bit time is `32 · 4^n · (N + 1)` module clocks (`official` [5], `crates/top-sh7750/src/scif.rs:42-43`).
    - With `n = 0` and `SCBRR2 = 80` (`0x50`): `32 × 81 = 2,592` module clocks/bit = **19,241.90 bit/s** (**+0.22%** vs 19,200 bit/s; 519.70 µs per 10-bit frame).
    - If a console ran at the nominal 50.000 MHz module clock instead of 49.875 MHz: `50,000,000 / 2,592` = **19,290.12 bit/s** (**+0.47%**).
    - Cumulative drift across a 10-bit 8N1 frame is ~2.2% of one bit at 49.875 MHz (~4.7% at 50 MHz), well inside standard ~±5% UART midpoint-sampling tolerance (`official` [5] framing math; actual Dreamcast `SCBRR2` register setting across retail discs is `unknown`).
  - Whole-exchange duration: one captured upload took ~270 ms; mid-record pauses caused the handheld reader to abort (`single-source` [4]). Exact inter-byte gap timeout and retail `SCBRR2`/clock-select settings are `unknown` ([U-3402](../unknowns/U-3402-ngp-dc-scif-gap-and-baud.md)).
  - Exact clock ratio between TopEmu domains: `12,288,000 / 402,192,000,000 = 32 / 1,047,375` (`gcd = 384,000`).
- **Which side's software drives it**
  - Both sides run their own UART software (`official` [1], `single-source` [4]). On the Pocket, the two captured uploads used the BIOS communication calls (`VECT_COM*`, 64-byte interrupt-driven ring buffer); the Pocket polls with a single probe byte while waiting on its link menu, and some titles drive SIO0 directly in their own interrupt handler (`single-source` [4]). On the Dreamcast, the player selects the link mode from the console menu and waits/acknowledges the Pocket's `0xFF`-delimited request (`official` manual menu flow cited in [ngp-dreamcast-link.md](ngp-dreamcast-link.md); byte exchange `single-source` [4]).
  - Neither console embeds or controls the other's CPU or memory.
- **Implication for modelling:**
  - `top-sh7750::scif` already operates at **whole-frame (byte) granularity**, emitting a byte when the stop bit begins and accepting bytes via `Scif::receive` (`crates/top-sh7750/src/scif.rs:7-11`).
  - Modelling `NEOP-22020` as a **byte + handshake (`TX`, `RX`, `RTS`, `CTS`, plus link-sense)** endpoint on emulated time matches both the hardware's asynchronous contract and the existing SCIF model. Bit-level wire transitions are unnecessary unless a title bit-bangs `SCSPTR2` directly (which is not known to occur in retail links).

### 1.2 Game Boy Advance ↔ GameCube (`DOL-011`)

- **What travels on the wire**
  - GameCube side (6-pin controller port): **one bidirectional open-drain serial data line (`DATA`)** speaking Nintendo's **JOY Bus** protocol, plus 3.3 V logic supply, 5 V supply, and GND (`consensus` [6][7][8]).
  - GBA side (6-pin EXT connector in JOY Bus mode, `RCNT[15:14] = 11b`): separate **`SI`** (receive from GameCube) and **`SO`** (transmit to GameCube) pins at 3.3 V CMOS logic; **`SC` and `SD` are driven low** during JOY Bus operation (`official` [9], `consensus` [6][10]; see also `crates/top-gba/src/sio.rs:183-188` and [U-2679](../unknowns/U-2679-gba-sio-uart-joybus.md)). The cable does not power the GBA (`official` [6]).
  - Cable housing: discrete circuitry (transistors, resistors, diodes, decoupling capacitors; no microcontroller) adapts the GameCube's single bidirectional line and 5 V rail to the GBA's separate 3.3 V `SI`/`SO` lines (`single-source` community teardowns [7][11]). Exact schematic, resistor values, propagation delay, and `SC`/`SD` termination in the retail `DOL-011` housing remain `unknown` ([U-3401](../unknowns/U-3401-dol011-circuit-and-si-timeout.md)).
  - Physical bit encoding (JOY Bus, MSB first): **4 µs nominal bit cell** (250 kbit/s nominal) using asymmetric pulse-width modulation on the single line (`consensus` [7][8][12]):
    - Bit `0`: ~3 µs low, ~1 µs high.
    - Bit `1`: ~1 µs low, ~3 µs high.
    - Host (console) stop bit: ~1 µs low, ~2 µs high (3 µs total).
    - Device (GBA) stop bit: ~1 µs low, ~3 µs high (4 µs total).
  - Command set (byte-level, payload words sent **little-endian** inside MSB-first wire bytes; `official` [9], corroborated in `crates/top-gba/src/sio.rs:187-212`):
    - `0xFF` (reset) → reply `00 04 <JOYSTAT>` (sets `JOYCNT.0` + optional IRQ).
    - `0x00` (status/ID poll) → reply `00 04 <JOYSTAT>`.
    - `0x14` (read GBA TX) → reply `<JOY_TRANS 4B LE> <JOYSTAT>` (sets `JOYCNT.2` + optional IRQ; status sampled before clearing `JOYSTAT.1`).
    - `0x15 <4B LE>` (write GBA RX) → reply `<JOYSTAT>` (loads `JOY_RECV`, sets `JOYSTAT.3` and `JOYCNT.1` + optional IRQ).
- **Who is clock master**
  - **GameCube is strictly the bus master (host); GBA is strictly the slave (device)** (`official` [9], `consensus` [6][10]).
  - There is no separate clock wire (`SC` is held low). The GameCube initiates every transaction; the GBA hardware state machine decodes incoming self-clocked pulses, shifts out the reply immediately after the host stop bit, and latches `JOYCNT` / `JOYSTAT` flags.
- **Timing tolerances**
  - GBA master clock: `16,777,216 Hz` (`GbaTimebase`: 375 ticks per master cycle, `6,291,456,000` ticks/s, `crates/top-time/src/gba.rs:97-99`). One nominal 4 µs JOY Bus bit is `67.11` GBA master cycles (1 µs = `16.78` cycles; 3 µs = `50.33` cycles).
  - GameCube master clock: `486 MHz` (CPU `162 MHz`, peripheral/EXI/SI bus `54 MHz`; **note:** no GameCube crate exists in TopEmu yet, so this rate is cited from public hardware docs [8]). At `54 MHz`, 1 µs = `54` cycles and 4 µs = `216` cycles.
  - Exact rational ratio between GBA domain and a 486 MHz GameCube clock: `6,291,456,000 / 486,000,000 = 131,072 / 10,125` (`gcd = 48,000`).
  - Minor pulse-width skew across retail consoles/accessories (~3.75/1.25 µs variants reported) is tolerated by the self-clocked falling-edge sampler (`single-source` [12]).
  - **Crucial difference from NGP–DC:** A full `0x14`/`0x15` round trip takes only ~5 bytes × 9 bits × 4 µs ≈ **180 µs** (~90 round trips fit inside a single 16.7 ms video field). GameCube software expects the GBA's reply within a tight SI response timeout before raising a no-response error; **exact SI timeout and GBA turnaround latency are `unknown`** ([U-3401](../unknowns/U-3401-dol011-circuit-and-si-timeout.md) and [U-2679](../unknowns/U-2679-gba-sio-uart-joybus.md)).
  - **Important comparison with `U-3400` / ADR-0040 C8:** Unlike GBA-to-GBA same-edge Normal/Multiplayer cables, **JOY Bus is half-duplex command/response with non-zero pulse duration** (~180 µs per command, 3 µs host stop bit before reply). A latency `L >= 1` receiver tick is therefore *natural* for JOY Bus — it does **not** inherit the `U-3400` same-edge blocker!
- **Which side's software drives it**
  - The GameCube drives every poll and transfer (including multiboot uploads of up to 256 KiB into GBA EWRAM via BIOS/bootrom JOY Bus handling). The GBA software (or its BIOS during JOY Bus multiboot) only prepares `JOY_TRANS`, responds to `JOYCNT` IRQs, and drains `JOY_RECV` (`official` [9]).
- **Implication for modelling:**
  - **Byte/command-level JOY Bus interface** already described in `crates/top-gba/src/sio.rs:199-212` (plus exact turnaround/frame duration timestamps) can sit cleanly on a bench cable with `L >= 1` tick — no sub-microsecond PWM edge simulation is required unless a homebrew device bit-bangs `DATA`.

### 1.3 Game Boy inside SNES — Super Game Boy / SGB2 (`ICD2`, #820)

Checked per #1199 to confirm whether it shares a model with cross-system cables:

- **Not a cable between two external consoles.** Physically it is a **single cartridge-mounted SoC (`SGB-CPU 01` / `CPU SGB2`) plus the `ICD2` bridge ASIC** inside one SNES machine (`crates/top-core/src/gb/sgb.rs:1-59`, `consensus` [13]).
- **What crosses the internal boundary (`crates/top-core/src/gb/sgb.rs:98-106`):**
  - 2-bit post-palette LCD pixel stream + H/V sync into a 4 × 512-byte character row ring buffer (`$6000`/`$6001`/`$7800–$780F`).
  - `JOYP` (`P14`/`P15`) 16-byte command packets (`$6002`/`$7000–$700F`).
  - Up to 4 multiplexed SNES joypads (`$6004–$6007` → `P10–P13`).
  - Clock divider (`$6003[1:0]`: ÷4, ÷5, ÷7, ÷9) and `/RESET` (`$6003[7]`).
  - Direct analog stereo audio (`SO1`/`SO2` → SNES cartridge pins 31/62), bypassing ICD2.
- **Clock ownership:**
  - **SGB1:** derived directly from the SNES master clock (`21.477272 MHz` NTSC → `4.295454 MHz` ÷5, **+2.41%** vs DMG; `21.281370 MHz` PAL → `4.256274 MHz` ÷5, **+1.48%**). Has **no link port** because the clock mismatch broke link sync (`consensus` [13][14]).
  - **SGB2:** dedicated `20.971520 MHz` crystal ÷5 = exact `4,194,304 Hz` (`2^22 Hz`), **0.00%** mismatch — and adds a **physical Game Boy link port** (`consensus` [13][14]).
- **Architectural boundary:**
  - SGB1 and SGB2 belong to **ADR-0041 physical containment** (one `System<C>` with `contains` in `top-snes` / `top-gb`), **not** the ADR-0040 multi-machine bench.
  - SGB2's *external* link port is simply a `DomainId::Gb` `LinkEnd` that plugs into an ordinary same-rate Game Boy cable (equal clock rate with a DMG/CGB seat on `2^24 Hz` `DomainId::Gb`). Note that if an SGB2 is ever seated on the bench against a Game Boy, the SGB2 *machine* exposes a `Gb` link connector — the SNES host clock (`SnesMaster`) does not leak onto the cable.

### 1.4 Side-by-side comparison

| Property | NGP ↔ Dreamcast (`NEOP-22020`) | GBA ↔ GameCube (`DOL-011`) | SGB1 / SGB2 (`ICD2`) |
| --- | --- | --- | --- |
| Physical form | External serial cable with active box | External controller-port cable with discrete level-shift/mux box | Cartridge containing GB SoC + bridge ASIC |
| TopEmu boundary | Bench cable (ADR-0040) | Bench cable (ADR-0040) | Containment (ADR-0041); SGB2 ext. port is a `Gb` bench connector |
| Wire signals | TX, RX, RTS, CTS, link sense (3.3 V on DC side; NGP side `U-1320`) | Single bidirectional `DATA` ↔ split `SI`/`SO`, `SC=0`, `SD=0` (3.3 V GBA) | Internal LCD/sync, `JOYP`, `/RESET`, `XI`, analog `SO1`/`SO2` |
| Clock master | Neither (async 8N1 UART, resync per start bit) | GameCube strictly (half-duplex JOY Bus) | SNES master (SGB1) / own 20.97 MHz crystal (SGB2) |
| Nominal rate / framing | 19,200 bit/s 8N1 (~520 µs/byte) | 250 kbit/s PWM, 4 µs/bit (~180 µs per 0x14/0x15 txn) | Parallel/continuous line-rate pixel stream |
| Clock-rate mismatch | `32 : 1,047,375` (`12.288 MHz` vs `402.192 GHz`); +0.22% baud error at `SCBRR2=80` | `131,072 : 10,125` (`6.291 GHz` vs `486 MHz`) | SGB1: +2.41% NTSC / +1.48% PAL (no link); SGB2: 0.00% |
| Minimum natural latency | `>= 1` receiver tick (async start-bit detection) | `>= 1` receiver tick (3 µs host stop bit before reply) | Same-machine synchronous/catch-up |
| Software driver | Both ends (BIOS calls or custom IRQ) | GameCube polls; GBA responds via `JOY_*` / IRQ | Embedded GB runs cart; SNES runs SGB BIOS |
| Existing repo support | Both machines exist; `BRD-09` and `#1194` missing | GBA `sio.rs` spec exists; no GameCube core | `crates/top-core/src/gb/sgb.rs` spec exists |

---

## 2. Audit of the base: what exists vs. what is missing

### 2.1 What ADR-0040, ADR-0041, ADR-0065, and `top-session` already give

1. **Exact unequal-rate instant math (`top-workbench`).**
   - `Instant` compares two ticks from *any* two rational rates with zero floating point using 192-bit cross-multiplication (`crates/top-workbench/src/instant.rs:15-60`).
   - `SeatClock::first_edge_at_or_after` computes the exact T2 ceiling via bisection without denominator growth (`crates/top-workbench/src/instant.rs:182-214`).
   - Unlinked seats of completely different rates (e.g., 59.95 Hz NGP and 59.94 Hz / 50 Hz Dreamcast) already schedule, save, load, hold/release, log, and replay deterministically on `Bench<S>`.
2. **Kernel-free cable and link-end contracts (`top-workbench`).**
   - `LinkEnd` (`deliver`, `take_drives`) and `Cable` (`kind`, `revision`, `latency`, `slice`, `accepts`, `deadline`, `settle`, `save`, `restore`) exist (`crates/top-workbench/src/cable.rs:41-72`, `seat.rs:96-105`).
   - `CableEnd::Outside` already reserves a place for a non-seat peer (C9, `crates/top-workbench/src/identity.rs:46-58`), which can host a synthetic loopback peer or external bridge for #1194 before a second machine is attached.
   - `SeatSink::mark` / `take_back` and `Seat::rearm` already exist for speculative rollback (`crates/top-workbench/src/seat.rs:86-90`, `167`).
   - `BenchFile` (`TOPB` v1) already stores per-seat `(edge, ticks, held, image)` and per-cable `(run, outside, arrivals, state)` with `schemas/bench.lock` pinning (`crates/top-workbench/src/file.rs:42-92`).
3. **Working single-family bench cable precedent (`gb_phone`).**
   - `crates/top-runtime/src/bench/gb_phone.rs` implements `Cable` + `LinkEnd` (`PHONE_JACK`) + `Seat` (`GbPhoneSeat`) over `GbPairSession::advance_on_line`, proving the `LinkEnd` queue + `TurnBound::Until` driving loop works end-to-end — though only on equal-rate `DomainId::Gb` seats.
4. **Existing same-system link sessions (`top-session`).**
   - `GgPair` (`gg_pair.rs`), `GbPair` (`gb_pair.rs`), `GbQuad` (`gb_quad.rs`), and `LynxLink` (`lynx_link.rs`) are fused same-domain compositions with `L = 1` tick; ADR-0040 §2.8 schedules migrating them to the bench one family at a time.
   - `GbaLink` (`gba/link.rs`, `crates/top-core/src/gba/link.rs`) is fused with **same-edge** wire resolution and stays fused per C8 until [U-3400](../unknowns/U-3400-gba-link-wire-latency.md) is settled. As noted in §1.2, GBA **JOY Bus** does *not* share that same-edge requirement.
5. **Control declarations (ADR-0065).**
   - Steps 1–4 and 7 are on `main`: `DevicePath`, `DeviceControls`, `HostEventKind::Device` (tag 42), generic latch, mapping page, and light probe. Cross-system pairs can reuse declared controls once ADR-0065 step 8 lands.
6. **Locked-time desktop shell (`apps/top-app/src/desktop/locked.rs`).**
   - Two-screen layout, hold/release, advance-one-field, split-stereo balance control, bench rewind, and bench slots already work for two unlinked seats.

### 2.2 Exactly what is missing for two different families to share one cable

| # | Gap | Scope | Exact site in repository | Why it blocks cross-system links |
| --- | --- | --- | --- | --- |
| G1 | **Equal-clock gate (T5)** | **Any cross-family cable** | `crates/top-workbench/src/bench/linked.rs:193-199` | Refuses any cable whose seat clocks differ in `rate()` or `phase()` with `CableError::UnequalClocks`. |
| G2 | **Single-integer cable clock** | **Any cross-family cable** | `crates/top-workbench/src/bench/linked.rs:39-75`, `123-157`, `321-355`, `611-656`; `cable.rs:43-66` | `Link::run`, `Place::{done, given, placed}`, `Drive::at` (`:69-75`, used at `:150`, `:340`), `Arrival::at`, `Cable::{latency, slice, deadline, settle}` are all untyped `u64` ticks assuming `1 seat edge == 1 cable tick` (`from + (time.edge - start.edge)` and `start.edge + (goal - from)`). |
| G3 | **Equal-place save validation & hold/release (H4)** | **Any cross-family cable** | `crates/top-workbench/src/bench.rs:689-717`; `bench/linked.rs:696-733` | `release_at` shifts every seat of a component by the same integer `waited: u64` ticks; `check_cables` asserts `place(seat) == place(&link.seats[0])` (identical `ticks` and `held`). |
| G4 | **No `TurnBound::Until` on `FieldSeat` or single-console sessions** | **Any cross-family cable** (per-session adapter) | `crates/top-runtime/src/bench/seat.rs:270-272`; no `link_end` adapter in `crates/top-session/src/ngp.rs` | `FieldSeat::turn` rejects `TurnBound::Until` with `SeatFault::Contract` and returns `None` from `link_end`. Each participating family needs a sub-field `advance_to(target)` + `LinkEnd` adapter (following `gb_phone.rs`). |
| G5a | **NGP SIO0 endpoint (#1194)** | **NGP–DC only** (also NGP–NGP #310) | `crates/top-core/src/ngp/mcu/serial.rs:2-3` | NGP SIO0 is disconnected TX-only with provisional CTS0 high. |
| G5b | **Dreamcast SCIF board wiring (`BRD-09`)** | **NGP–DC only** | `crates/top-dc/src/lib.rs`, `crates/top-machine-dc/src/lib.rs` | `top-sh7750::scif` is implemented and tested, but `top-dc` / `top-machine-dc` do not instantiate or expose it yet (**paused by owner**). |
| G5c | **GameCube core + SI controller + GBA JOY Bus wire adapter** | **GBA–GC only** | Missing GameCube family; `crates/top-gba/src/sio.rs:183-212` | No GameCube crate exists; GBA JOY Bus needs a bench-facing `LinkEnd` adapter and `U-3401` / `U-2679` tolerances. |
| G6 | **`BenchRuntime` cannot mount cables** | **Any cross-family cable** (and any equal-rate bench cable) | `crates/top-runtime/src/bench/stage.rs:423`; `apps/top-app/src/desktop/locked.rs` | `stage.rs` calls `Bench::power_on` (not `power_on_with`), so no cabled component can run through the runtime thread or desktop UI. |
| G7 | **Rewind & mid-field cuts across cabled components** | **Any cross-family cable** | `crates/top-runtime/src/bench/history.rs:60-150`; `bench/stage.rs` | `history.rs` captures per seat once per bench turn using `session.rewind_session()` (`capture_rewind()`), which assumes field-aligned cuts. Cabled turns end on a **slice grid** (ADR-0040 S5) that does not align with either seat's raster boundary — especially when seat rates differ (59.95 Hz vs 59.94 Hz / 50 Hz). `Bench::save` rejects ragged/interrupted turns, and `history.rs` has no snapshot for `CableState` separately from `Bench::cut()`. |
| G8 | **Run-ahead & `early_starts` on cabled seats** | **Deferred / policy** (not a blocker) | `crates/top-workbench/src/bench.rs:1068`; ADR-0040 §2.9 | Cabled seats are excluded from `early_starts` (correct: they share mutable cable state). Per-seat run-ahead is refused on cabled seats and stays refused in v1. |
| G9 | **Bench player-based input routing (ADR-0065 §7)** | **Needed for non-pad pairs (e.g. GBA–GC)**; optional for pad-only pairs (NGP–DC) | `crates/top-workbench/src/router.rs:14-49`; `crates/top-runtime/src/bench/input.rs:248` | `InputRouter` still produces 16-bit `HostEventKind::Pad` events. A GameCube controller (analog stick + analog triggers) or any future declared device cannot route cleanly across heterogeneous seats until ADR-0065 step 8 lands. |
| G10 | **Desktop UX for choosing a cable & showing two-system links** | **Any cross-family cable** (interactive desktop; headless works without it) | `apps/top-app/src/desktop/locked.rs` | Locking time currently only links two unlinked sessions by re-spawning them without cables. There is no cable selector, no display of link status / connected ends, and no rule for mapping player 1 to both machines vs player 1 to console + player 2 to handheld (or one player holding the handheld as controller). |

**Summary by scope:**
- **Required by ANY cross-family cable:** `G1` (lift T5), `G2` (cross-grid cable clock), `G3` (unequal-grid hold/release and `check_cables`), `G4` (sub-field `TurnBound::Until` + `LinkEnd` per participating seat), `G6` (`BenchRuntime` calling `power_on_with`), `G7` (slice-cut rewind with `CableState`), and `G10` (desktop cable selection/status, for interactive use).
- **Specific to one pair only:** `G5a` (NGP SIO0, shared with #310) and `G5b` (Dreamcast `BRD-09`, paused) are **NGP–DC only**; `G5c` (GameCube core/SI + GBA JOY Bus adapter) and `G9` (analog/declared-device routing via ADR-0065 §7) are required by **GBA–GC** (with `G9` also benefiting any future non-pad system).
- **Deferred / policy only:** `G8` (`early_starts` and run-ahead on cabled seats stay disabled in v1).

### 2.3 Answers to the four questions in issue #1199

1. **How two components with different timebases share one emulated clock, and who decides event order:**
   See §3.1 — keep each seat on its own `top-time` domain, let `top-workbench::Instant` (exact 192-bit rational seconds) order all events across the component, store each `Arrival` on the **receiver's own `u64` grid**, and apply ADR-0002's ceiling rule (`first_edge_at_or_after`) with a deterministic tie-break `(instant, cable_index, end_index)`.
2. **One savestate for both systems, plus rewind and run-ahead across the pair:**
   `BenchFile` (`TOPB`) already stores one atomic state containing both seats' ordinary single-system images plus `CableState` (`file.rs:100-112`); loading is already all-or-nothing (`bench.rs:845-895`). What changes for unequal-rate cables is `CableState` v2 (storing per-seat `(edge, ticks)` anchor and per-end receiver-grid `Arrival`s, not a shared `run: u64` — §3.1). For **rewind**, `history.rs` must store whole-component checkpoints (or require `rewind_session` to capture at slice cuts, not only field cuts) and record `BenchCut` at completed slice boundaries. **Run-ahead** stays explicitly refused on cabled components (as ADR-0040 §2.9 already specifies) until a component-level latency/cost need is proven.
3. **How the desktop shows two screens and maps inputs to both:**
   Reuse `apps/top-app/src/desktop/locked.rs` (two-screen layout, split-stereo balance control, hold/release, pause/slots). Add: (a) a cable choice when locking two compatible systems (matched by connector kind, e.g. `ngp-sio` ↔ `dc-scif`), (b) completion of ADR-0065 step 8 so `Route` carries host-player identity and each seat translates through its own `DeviceControls` (essential once GameCube analog controls exist; NGP/DC can even start earlier with `Pad`), and (c) showing each seat's own instant and cable activity indicator.
4. **Relationship to same-system links (#310, #518, #818):**
   **One link model, one `Cable` trait, one `Bench` loop.** When all seats share equal rates and phases, the law revision 2 rules reduce identically to law revision 1 (`first_edge_at_or_after` becomes the identity, `waited_i` is equal across all seats). `GgPair`, `GbPair`, `GbQuad`, and `LynxLink` migrate onto this same contract per ADR-0040 §2.8; NGP-to-NGP (#310) and NGP-to-DC (#1194/#1199) reuse the **exact same NGP SIO0 `LinkEnd`**; `GbaLink` (#518) stays fused only because of same-edge Normal/Multi resolution (`U-3400`), while GBA **JOY Bus** uses the bench contract directly.

---

## 3. Proposal for the architecture guardian (accept or refuse)

> This is a decision draft, not an ADR file. If accepted, it becomes **ADR-0040 law revision 2** (with a new `BENCH_FILE_VERSION = 2` row in `schemas/bench.lock` and a `LAW_REVISION = 2` bump — `v1` stays decodeable or explicitly versioned per append-only rules).

### 3.1 Smallest change to the base — alternatives compared

| Option | Idea | Assessment |
| --- | --- | --- |
| **A. Common integer LCM tick** | Compute `lcm(rate_a, rate_b)` and run law revision 1 on it | **Reject.** `lcm(12.288 MHz, 402.192 GHz) = 12.87 THz` overflows `u64` in ~16.5 days; adding GBA (`6.291 GHz`) + GC (`486 MHz`) exceeds 10¹⁵ Hz (overflows `u64` in hours). |
| **B. Per-end receiver-grid arrivals + exact `Instant` ordering (Law Rev 2)** | Keep every seat on its own `u64` grid; keep `Cable` on its own fixed `cable_rate() -> Ratio` (or nominal receiver tick); convert cross-grid timestamps only via `SeatClock::first_edge_at_or_after` (T2). | **Recommend.** Reuses `Instant` and `first_edge_at_or_after` already in `top-workbench`. Zero floating point, zero denominator growth, reduces **identically** to Law Rev 1 for equal-rate cables, and handles both byte-level UART (`NEOP-22020`) and sub-field command/response (`DOL-011`). |
| **C. Field-boundary byte queue** | Exchange buffered bytes only once per video field | **Reject as the general contract.** Loses sub-field timing: breaks mid-record gap semantics on NGP–DC (`single-source` [4]) and cannot model ~180 µs JOY Bus round trips on GBA–GC at all. (Still usable as a private test mock behind `CableEnd::Outside`.) |

**Exact contract for Option B (Law Revision 2) — minimal delta to `top-workbench`:**

1. **Cable clock & latency (replacing single shared `u64` ticks):**
   - `Cable::rate(&self) -> Ratio` — the cable's own fixed nominal clock (e.g., `19_200 * 16` or `DcTimebase::MODULE_CLOCK` for a UART cable, `54_000_000` Hz for JOY Bus; for equal-rate cables, simply the seats' shared rate). **Zero new math types** — `Ratio` is already in `top-host-api`.
   - `Cable::latency(&self) -> NonZeroU64` — `L` in **cable ticks** (must correspond to `>= 1` tick of every attached seat; checked at `power_on_with`!).
   - `Cable::slice(&self) -> NonZeroU64` — slice period in **cable ticks** (`<= min(nominal field)` across seats).
   - `Cable::deadline(&self) -> Option<u64>` and `Cable::settle(&mut self, at: u64, driven: &[(u8, u64)], out: &mut Levels)` — **unchanged signatures!** The cable still runs on one clean integer `u64` clock (`Link::run`, zero denominator blow-up!).
   - **Boundary translation happens solely in `bench/linked.rs`:**
     - `Seat::collect`: maps each seat drive at seat edge `e_i` to `t = clock_i.instant(e_i)`, then to `cable_tick = cable_clock.first_tick(t)` (T2 ceiling). Multiple drives that land on the same `cable_tick` preserve last-write-wins per end, settled in `(cable_tick, cable_idx, end_idx)` order.
     - `Cable::settle` outputs `(end_j, value)` due at `t_arr_cable = cable_tick + L`. Map that once to receiver `j`'s own grid: `recv_edge_j = clock_j.first_edge_at_or_after(cable_clock.at_ticks(t_arr_cable))`. Store `Arrival { at: recv_edge_j, end, value }` in `CableState` — guaranteed monotonic and strictly ahead of `front`!
     - `goal` for seat `i` when component frontier (minimum `Instant` across seats) is `front`: `limit_instant = cable_clock.at_ticks(cable_clock.first_tick(front) + L_cable)`, clamped to `min(target_instant, limit_instant)`, mapped via `clock_i.first_edge_at_or_after(limit_instant)`.
   - **Fast-path equivalence:** When `seat.rate() == cable.rate()` and `phase == 0` for all seats, `first_tick` and `first_edge_at_or_after` return the exact input tick unchanged — **100% bit-identical to Law Rev 1**.
2. **Hold/release (H4) for unequal-rate components:**
   - Replace the single `waited: u64` shift in `release_at` with per-seat `waited_i = clock_i.first_tick(now) - at_i.ticks()`, and record `cable_waited = cable_clock.first_tick(now) - link_instant` only when advancing the bench clock (never advancing `link.run` itself, so the cable still never learns it waited).
   - A cable whose hardware cannot tolerate `< 1`-tick re-alignment residual on release may return `false` from `Cable::accepts_hold_alignment()` (default: `true` for async cables; `false` / exact-only for equal-rate legacy cables if desired).
3. **Wire payload encoding:**
   - Keep `LinkEnd`'s `u64` value word — it is already wide enough for **both** protocols without changing the trait:
     - **UART (`NEOP-22020`):** pack `(kind: u8, byte: u8, rts: u1, cts: u1, sense: u1, errors: u3)` into one `u64`.
     - **JOY Bus (`DOL-011`):** pack `(cmd/data byte, kind: host-tx / device-rx / reset / stop, flags)` into one `u64`.
   - No `Vec<u8>` or dynamic framing inside `LinkEnd`!
4. **Bench file (`TOPB` v2, append-only):**
   - `BENCH_FILE_VERSION = 2`: add `rate` (`numerator:u64 denominator:u64`) to `CableIdentity` or derive from `cable.rate()`, and let `check_cables` compare seats by `Instant` at their `(edge, ticks)` anchor rather than raw equal `ticks`. Keep `BENCH_FILE_VERSION = 1` decoding intact for existing tests/saves.
5. **Runtime & `FieldSeat`:**
   - Add an optional `SliceSeat` (or extend `FieldSeat` with a `TurnBound::Until` delegate) in `top-runtime/src/bench/` following the `gb_phone.rs` pattern, and change `stage.rs:423` to call `Bench::power_on_with` when fittings are supplied.
   - Do **not** alter `top-core`'s kernel, `top-time`, or any existing single-system savestate format.

**Contract details to pin when turning this draft into an ADR** (surfaced by review of PR #4354):
- **Fast-seat-ahead arrival strictness:** ensure each arrival is strictly ahead of the *receiver's* already-reached edge (not only the component minimum `front`), and include a test where a fast seat runs exactly to `limit_instant` while an arrival ceiling lands on that same edge.
- **Exact `L >= 1` seat-tick predicate:** state the check at `power_on_with` explicitly — either `L / cable_rate >= 1 / min_seat_rate` (so any drive advances past at least one full period of every seat regardless of phase), or the exact edge-advance check for every seat `j`. Note that `L = 1` tick at `MODULE_CLOCK` (`49.875 MHz`, `~20.05 ns`) is shorter than one NGP tick (`12.288 MHz`, `~81.38 ns`) and would fail the period check (`ceil(49.875 / 12.288) = 5`), and for UART `L` should reflect a real bit/byte latency rather than `1`.
- **Cable-clock anchor:** define the cable grid's anchor explicitly (power-on instant, phase `0`).
- **Horizon / `Option` mapping:** `first_tick` and `first_edge_at_or_after` return `Option`; state the error mapping (`BenchError::Horizon` / `SeatFault::BadCut`).
- **Same-tick same-end dedup and cross-cable tie-break:** state that the bench deduplicates multiple drives landing on the same `(cable_tick, end)` (last-write-wins) before calling `Cable::settle`, and applies the same `(cable_idx, end_idx)` tie-break to cross-cable deliveries at a single receiver edge.

### 3.2 First pair to build

**Build a synthetic unequal-grid pair first** (in `top-workbench` and `top-runtime` tests), **not** Dreamcast or GameCube.

Dreamcast work is currently **paused by the owner**, so keeping `top-dc` / `top-machine-dc` frozen means no real cross-system pair has both machines ready to touch right now. A synthetic unequal-grid pair validates every **any-cable** base gap (`G1`–`G3`, `G6`, `G7`) immediately, with zero ROM/BIOS media and zero dependency on paused or unstarted console cores:

- Two synthetic `Seat` implementations using the real reduced domain ratios:
  - `32 : 1,047,375` (`12.288 MHz` vs `402.192 GHz`, NGP–DC ratio)
  - `131,072 : 10,125` (`6.291 GHz` vs `486 MHz`, GBA–GC ratio)
- A synthetic UART-like `Cable` exercising `TX`/`RX`/`RTS`/`CTS`, latency mutants (`L-1`, `L+1`), hold/release across unequal grids, save/load (`TOPB` v2), slice-cut rewind, and lockstep vs speculative parity.

**First real console pair (once unpaused): Neo Geo Pocket Color ↔ Dreamcast (`NEOP-22020`).**
1. Both systems already exist in TopEmu (`System<Ngp>`; `top-sh7750::scif`, `top-dc`, and `top-machine-dc`), whereas GameCube has no crate, ADR, or plan yet.
2. `docs/research/dc/plan.md` already defines `BRD-09`, `LINK-01` (cross-family serial contract, G10), and `LINK-02` (NGP–DC cable, #1194).
3. `top-sh7750::scif` already exposes whole-frame byte delivery (`frame_clocks`, `receive`), and 19,200 bit/s (~520 µs/byte) is forgiving in slice granularity.
4. Neither NGP–DC nor GBA–GC JOY Bus is blocked by GBA's same-edge Normal/Multi cable unknown (`U-3400`).

### 3.3 Proposed order of work

Each step is small, independently testable, and respects the Dreamcast pause:

1. **Guardian decision:** accept or refuse Law Revision 2 (§3.1) and the synthetic-first ordering (§3.2). (If accepted, record it as an amendment to ADR-0040 or a short follow-up ADR.)
2. **Synthetic unequal-grid pair & Law Revision 2 (`top-workbench`, closes `G1`–`G3`):** add `Cable::rate()`, update `bench/linked.rs` to use `first_tick` / `first_edge_at_or_after` across `T2`/`C4`/`C5`/`H4`, bump `LAW_REVISION` and add `BENCH_FILE_VERSION = 2` (keeping `v1` decode). Tests: synthetic seats at ratios `32 : 1,047,375` and `131,072 : 10,125`, split vs unbroken determinism, save/load, hold/release, speculative vs lockstep parity, and latency mutants (`L-1`, `L+1`).
3. **Runtime cable mounting & slice-cut rewind (`top-runtime`, closes `G6`–`G7`):** wire `Bench::power_on_with` into `crates/top-runtime/src/bench/stage.rs`, keep run-ahead explicitly refused on cabled seats, and add component slice-cut rewind entries to `bench/history.rs`. Verified on the synthetic unequal-grid pair.
4. **NGP SIO0 black-box endpoint (#1194, closes `G5a` + NGP's `G4`):** wire `TX`/`RX`/`RTS`/`CTS` + link-sense in `crates/top-core/src/ngp/mcu/serial.rs` behind a `LinkEnd`-compatible queue and verify with a synthetic `CableEnd::Outside` loopback test (no ROM/BIOS, no Dreamcast touched). Same endpoint serves NGP-to-NGP (#310).
5. **Input routing (ADR-0065 step 8, closes `G9`) & desktop cable UI (`apps/top-app`, closes `G10`):** complete player-based routing for declared devices, add connector matching and cable selection to `desktop/locked.rs`, and show link status and per-seat instants. (Can land independently of Dreamcast.)
6. **Once Dreamcast resumes — Dreamcast SCIF board wiring (`BRD-09`, closes `G5b` + DC's `G4`) and NGP–DC cable (`LINK-02`):** expose `top-sh7750::scif` on `top-dc` / `top-machine-dc` with `TurnBound::Until`, define the `u64` UART wire word (`LINK-01`), verify `+0.22%` baud mismatch at 49.875 MHz with synthetic TX/RX programs on both seats, and check split-vs-unbroken hashes.
7. **Later — GBA ↔ GameCube (`DOL-011`, closes `G5c`):** once a GameCube family and `SI` controller exist, attach a JOY Bus cable unit speaking `0xFF`/`0x00`/`0x14`/`0x15` (`crates/top-gba/src/sio.rs:199-212`) over the exact same Law Revision 2 bench.
8. **Separate track — Super Game Boy (#820):** continues as ADR-0041 single-machine containment; if SGB2 later links to another Game Boy, its external port is an ordinary `DomainId::Gb` `LinkEnd`.

### 3.4 What this proposal intentionally does NOT do

- Does not change `top-core`'s kernel scheduler, `top-time`, or existing single-system savestate layouts.
- Does not model analog voltage levels, cable capacitance, or crystal drift (consistent with ADR-0040 T3).
- Does not settle `U-3400` (GBA same-edge Normal/Multi link).
- Does not add per-game unlock parsers, protocol scripts, or HLE bridges inside `top-core`.
- Does not enable run-ahead across cabled components in v1.

---

## 4. Unknowns

Already tracked in existing files (not duplicated):
- [U-1320](../unknowns/U-1320-ngp-inputs.md): `NEOP-22020` pinout, mid-cable driver inversion/buffering, link-sense level (`$B1.2`), clock-gear baud scaling, CTS/RTS usage by retail Dreamcast menus, monochrome compatibility, undecoded fields in remaining pairs.
- [U-2679](../unknowns/U-2679-gba-sio-uart-joybus.md): GBA JOY Bus pulse timing, `SC`/`SD` levels under cable, command IRQ delivery edges, and status sampling order.
- [U-3400](../unknowns/U-3400-gba-link-wire-latency.md): GBA-to-GBA same-edge link cable latency (does **not** block JOY Bus).
- [U-2072](../unknowns/U-2072-gb-sgb-icd2-register-decode-and-revisions.md)–[U-2075](../unknowns/U-2075-gb-sgb-packet-mlt-edge-cases-and-analog-audio.md): SGB / ICD2 hardware details.

New unknowns filed by this research (in the ADR-0040 bench range, `U-3400..U-3419`):
- [U-3401](../unknowns/U-3401-dol011-circuit-and-si-timeout.md): internal discrete level-shift/mux circuit topology, resistor values, propagation delay, and `SC`/`SD` termination of the retail `DOL-011` cable; maximum GameCube SI response timeout and turnaround latency accepted before a no-response error on `0xFF`/`0x00`/`0x14`/`0x15` transactions.
- [U-3402](../unknowns/U-3402-ngp-dc-scif-gap-and-baud.md): exact inter-byte gap timeout tolerated by Pocket link-menu software during an upload record before aborting, and the exact `SCBRR2`/clock-select values, flow-control mode, and baud-drift margin used by retail Dreamcast link software (cites [U-1320](../unknowns/U-1320-ngp-inputs.md) without extending it).

---

## 5. References

| Id | Source | Confidence |
| --- | --- | --- |
| [1] | SNK, *Serial Communication Reference Manual*, rel 1.0 (1998-12-09), transcription via [ngp-dreamcast-link.md](ngp-dreamcast-link.md) [S2] | `official` |
| [2] | `crates/top-core/src/ngp/mcu.rs:70-72,273-295,388-445` and `crates/top-core/src/ngp/mcu/serial.rs:1-162` (TMP95C061 SIO0 spec & current implementation) | `official` / `single-source` |
| [3] | Marcus Comstedt, *Dreamcast Programming — PC Serial Adaptor* (2004-10-31), <http://mc.pp.se/dc/serifc.html>, cited in [ngp-dreamcast-link.md](ngp-dreamcast-link.md) [C1] | `single-source` |
| [4] | Community capture notes (`docs/PROTOCOL.md`), cited in [ngp-dreamcast-link.md](ngp-dreamcast-link.md) [P1] (disassembly listing not used) | `single-source` |
| [5] | Renesas, *SH7750, SH7750S, SH7750R Group User's Manual: Hardware*, ch. 16 (SCIF), reflected in `crates/top-sh7750/src/scif.rs:1-110` | `official` |
| [6] | Nintendo, *DOL-011* cable overview & official pinout/power notes; `AGB-06-0001-002B6` pp. 137–154 (referenced in `crates/top-gba/src/sio.rs:252-253`) | `official` |
| [7] | GBATEK, *GBA Communication Ports — SIO JOY Bus Mode*, <https://problemkaputt.de/gbatek.htm#gbacommunicationports> (also cited in `crates/top-gba/src/sio.rs:241-242`) | `single-source` / `consensus` with [6] on pin roles |
| [8] | N64brew / GameCube Joybus protocol documentation, <https://n64brew.dev/wiki/Joybus_Protocol> (4 µs nominal cell, 1/3 µs asymmetric PWM, 3 µs host stop bit, 250 kbit/s) | `consensus` |
| [9] | `crates/top-gba/src/sio.rs:183-212` (JOY Bus registers, `JOYCNT`, `JOYSTAT`, `0xFF`/`0x00`/`0x14`/`0x15` commands) | `official` / `consensus` |
| [10] | Rodrigo Copetti, *GameCube Architecture*, controller/JOY Bus overview | `consensus` (secondary) |
| [11] | Community `DOL-011` and clone PCB teardowns (discrete transistors, resistors, diodes, capacitors; no IC) | `single-source` |
| [12] | Community Joybus oscilloscope measurements (minor ~3.75/1.25 µs pulse-width variance) | `single-source` |
| [13] | `crates/top-core/src/gb/sgb.rs:1-125,173-235` (ICD2 register map, SGB1/SGB2 clocks, row buffers, `JOYP` packets) | `consensus` |
| [14] | Hardware clock analysis (SGB1 `21.477 MHz ÷ 5` vs SGB2 `20.971520 MHz ÷ 5`, link port omission) | `consensus` |
| [15] | [ADR-0040](../adr/0040-multi-machine-bench.md), [ADR-0041](../adr/0041-pluggable-connections-mega-drive.md), [ADR-0060](../adr/0060-dreamcast-family.md), [ADR-0065](../adr/0065-controls-pointers-and-vibration.md) | repository ADRs |
| [16] | `crates/top-workbench/src/{instant,seat,cable,identity,file,router,bench}.rs`, `crates/top-workbench/src/bench/linked.rs`, `crates/top-runtime/src/bench/{mod,seat,port,input,history,gb_phone,stage}.rs`, `apps/top-app/src/desktop/locked.rs` | repository source |
