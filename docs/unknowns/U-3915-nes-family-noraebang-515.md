---
system: nes
component: "Family Noraebang karaoke cartridge (mapper 515.0)"
question: "What are the exact GAL16V8 register decode masks, GM0832 SPI ADC timing/bias, R $6000 test readout, K-663A vs YM2413 patch/clock/mix differences, and power-on latch values on physical Family Noraebang PCBs?"
impact: medium
impact_note: "Affects microphone VU/scoring readout, mirror-address writes, K-663A analog mix calibration, and cold-boot latch state"
filed_from: "[Family Noraebang board specification](../../crates/top-cart/src/nes/tier2/noraebang.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3915 — Family Noraebang (`515.0`) decode masks, microphone ADC, and K-663A audio

## Question

Physical reverse engineering of the Korean *Family Noraebang* (Open Corp. /
Daou, 1994) karaoke cartridge (`NES 2.0` mapper `515.0`) leaves several
board-level details open across revisions:

1. **PRG latch decode mask (`$E003` vs `$E00F`):** The NESdev wiki lists
   `$8000` with mask `$E00F` because `A0–A3` reach `GAL16V8` pins `6–9`,
   whereas krzysiobal's dumped older `GAL16V8` decodes `REG-CLK` with mask
   `$E003` (`A1 = 0, A0 = 0`, ignoring `A2–A3`). Whether later PCB revisions
   narrow the decode to `$E00F` is unverified.
2. **Microphone ADC (`GM0832`) register mask, polarity, and silent bias:**
   The exact address mask for `$C002` (SPI `/CS`) and `$C003` (SPI `CLK`),
   whether `/CS` is active-low (`D7 = 0` selects) across all PCB revisions,
   whether data shifts on rising or falling `CLK`, the exact `GM0832` channel
   configuration (`DI` wiring), and the idle silent ADC output code (rectified
   envelope `0x00` vs AC-coupled mid-scale `0x80`) are not settled by a
   working hardware capture. Krzysiobal's dumped older `GAL16V8` uses the
   undocumented `SYN=0, AC0=0` mode and did not produce microphone readings.
3. **`R $6000` YM2413 test-data readout:** Reading `$6000` asserts `/CS = 0`,
   `/WE = 1`, `A0 = 0` on the `K-663A`. The Yamaha `YM2413` 1986 datasheet
   notes serial test readout on `D0–D1` (`U-0481`), while the application
   manual marks it bus-inhibited. Neither `YM2413` nor `K-663A` silicon
   captures exist for this read path.
4. **`K-663A` vs original `YM2413` equivalence, clock source, and audio mix:**
   Swapping `K-663A` for a genuine `YM2413` reproduces melody and rhythm
   playback (`hw-measured`), but die-level patch ROM identity, write-wait
   tolerances, whether `K-663A` uses a dedicated 3.579545 MHz crystal or a
   divided console clock, and the analog `KA22134` amplifier/filter response
   (and hardware isolation from Famicom pins 45/46) are unmeasured.
5. **Power-on and warm-reset state:** The `74LS374` PRG latch has no clear
   pin, so power-on state is physically undefined. Whether `K-663A` `/IC` is
   triggered only by RC power-on or also by an `M2` reset detector is
   unconfirmed.

## Why it matters

Five unlicensed catalogue entries (`Family 노래방` base 1 MiB cartridge plus
four expansion song cartridges `DS-H352`–`DS-H355`) use mapper `515.0`.
Incorrect PRG or expansion-slot decode breaks song selection, while ADC
readout and `K-663A` mixing govern the karaoke microphone meter and FM music
balance.

## What the references say

- **NESdev Wiki (`NES 2.0 Mapper 515`, oldid `22771`, `single-source`):**
  Documents `$8000` (`mask $E00F`) as `[RBBB BBBB]` (`R = 1` internal 1 MiB,
  `R = 0` external expansion ROM placed before the final 1 MiB; `$C000–$FFFF`
  fixed to the last internal bank; no bus conflicts), `$6000/$6001` (`mask $E003`)
  for `YM2413` index/data, `R $6000` for test-register readback, `R $6003`
  (`mask $E003`, `D7`) for SPI ADC data, and `$C002`/`$C003` (unknown mask,
  `D7`) for SPI chip select and clock. Notes that the board does not mix 2A03
  audio with `YM2413` output.
- **NESdev Forum thread `t=16124` (krzysiobal, lidnariq, NewRisingSun):**
  - Krzysiobal's dumped `GAL16V8` equations (`hw-measured`) give
    `YM-!CE!` at `$6000` (`mask $E002`), `REG-CLK` at `$8000` (`mask $E003`),
    `PRG-!OE! = (!PRG-A21 & !CPU-A14) | (!CPU-R/!W!) | CPU-!ROMSEL!`
    (confirming no bus conflicts and empty expansion-slot open bus), and
    `CPU-D7` driven on `$6003` reads (`mask $E003`) with `ADC-D` decoded on
    `$C002/$C003/$E002/$E003` writes (`!ROMSEL=0, A14=1, A1=1`).
  - Krzysiobal verified (`hw-measured`) that replacing `K-663A` with an
    original `YM2413` reproduces melody and rhythm audio (without the clone's
    idle buzz).
  - Lidnariq identified the `GM0832` (`ADC0832`-compatible) 8-pin serial ADC
    and `KA22134` dual amplifier, and noted that the dumped `GAL16V8` fusemap
    sets `SYN=0, AC0=0` (undefined in Lattice's datasheet).
  - NewRisingSun confirmed (`single-source`) that the game uses the default
    `YM2413` instrument ROM and rhythm mode, and that combined images place
    expansion PRG before the final 1 MiB base ROM.
- **`nes20db.xml` (blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`):**
  Lists five entries: one `1024 KiB` base image, one `1152 KiB` (`128 KiB`
  expansion + `1024 KiB` base), and three `1536 KiB` (`512 KiB` expansion +
  `1024 KiB` base), all with `8 KiB` CHR-RAM, vertical mirroring, no battery,
  and NTSC timing.

## How it could be settled

Dump a working newer-revision `GAL16V8` (with functioning microphone meter),
capture logic-analyzer traces of `$C002`/`$C003`/`$6003` and `R $6000` on real
hardware, measure the `K-663A` clock pin and `KA22134` analog stage, and dump
the `K-663A` patch outputs against an original `YM2413`.

## Current implementation choice

Decode `$8000` with mask `$E003` (no bus conflicts; non-power-of-two external
expansion ROM sizes wrap modulo `ext_banks`), `$6000/$6001` with mask `$E003`
forwarding to a sibling `top-ym2413::Ym2413` clocked on the exact 3.579545 MHz
rational step ratio (`YM2413_GAIN = 8` into signed Q15, mixed alongside 2A03
APU stems through the standard expansion-audio path rather than disconnecting
2A03 audio as the physical `KA22134` output stage does, and serialized in
optional `NOPL` v1), leave `R $6000` open bus, model `$C002`/`$C003`
(`mask $C003`) as an isolated active-low `/CS` and rising-edge `CLK` SPI stub
with `R $6003` (`mask $E003`) driving `D7 = 0` (`mask = 0x80`), start cold on
internal bank `0` (`0x80`) with `/CS` high, and retain latches and `YM2413`
state across `M2`-only console warm reset.
