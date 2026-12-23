---
system: tdo
component: "Kanji ROM / `ADBIO` / `AnvilFeature`"
question: "How does Anvil map Kanji ROM (`0x0380_0000` + `MADAM+0x44` bit 5 vs `0x0600_0000`), what does `ADBIO` read as input, what returns on unpopulated `ROM2`, and what is the native Sanyo TRY Kanji dump?"
impact: medium
impact_note: "required for accurate Japanese FZ-10JA (Anvil) and Sanyo TRY Kanji rendering"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1075 — Kanji ROM Anvil `0x0380_0000` decode, `ADBIO` input readback, and Sanyo TRY dump

- System — `tdo`
- Component — Kanji ROM / CLIO `ADBIO` / MADAM `AnvilFeature`
- Impact — **medium** — required for accurate Japanese FZ-10JA (Anvil) and Sanyo TRY Kanji rendering
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-machine-tdo/src/pbus.rs`), S-3DO-IO #448, M-3DO epic #422; cross-reference #427 and #433

## Question

On Anvil-chipset Japanese consoles (`FZ-10JA`), does MADAM `AnvilFeature` (`0x0330_0044`) bit 5 (`MADAM_AddedROM`) expose the 1 MiB Kanji ROM at `0x0380_0000..0x038F_FFFF` (as Portfolio's `ramdevice.c` states), at `0x0600_0000` (as Opera's memory map comment implies), or both; what does CLIO `ADBIO` (`0x0340_0084`) read back when direction bits `7:4` are configured as inputs; what does reading `ROM2` return on non-Japanese consoles with no Kanji ROM fitted (`0xFF`, `0x00`, or `ABT_ROMF`); and what is the verified hash of the native Sanyo `IMP-21J` TRY Kanji ROM?

## Why it matters

Japanese titles (*Lucienne's Quest*, *Policenauts*, *Twinkle Knights*, etc.) load Shift-JIS `JFNT` fonts from `ram` unit 5 (`DEVUNIT_KANJIROM`). If Anvil firmware uses `0x0380_0000` + `AnvilFeature` bit 5 while the emulator only hooks `ADBIO` bit 2 at `0x0300_0000`, `FZ-10JA` BIOSes will fail to read Kanji glyphs.

## What the references say

- **Portfolio OS** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/app/oper/ramdevice.c:75-77,220-232,337`, `src/includes/madam.h:290`, `src/kernel/includes/clio.h:350-367`, `official (vendor source)`) — states explicitly that Green boards map Kanji ROM at `0x0300_0000` via CLIO `ADBIO` bit 2, whereas Anvil boards map it in Big Trace space at `0x0380_0000` selected by MADAM `AnvilFeature` (`0x0330_0044`) bit 5.
- **Opera libretro** (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_clio.c:139,515-525`, `libopera/opera_arm.c:2102-2110`, `single-source (Opera)`) — implements only the `ADBIO` bit-2 bank-switch, mirrors the active `ROM` pointer at both `0x0300_0000` and `0x0600_0000`, and zeroes `ROM2` when unloaded.
- **MAME** (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do.cpp:159,179,526,735-780`, `src/mame/misc/3do_clio.cpp:451-470`, `single-source (MAME)`) — implements only `ADBIO` bit-2 bank-switching at `0x0300_0000`, fills unpopulated Kanji space with `0xFF`, notes uncertainty on `3do_fz10j`, and marks Sanyo `3do_try`'s Kanji ROM `BAD_DUMP`.

## How it could be settled

Run a ROM-bank read probe on a Japanese `FZ-1J` (Green), `FZ-10JA` (Anvil), a non-Japanese `FZ-1`, and a Sanyo `IMP-21J`, testing `ADBIO` input/output readback, `0x0300_0000`, `0x0380_0000`, `0x0600_0000`, and `MADAM.AnvilFeature` bit 5, and dump/hash the Sanyo TRY Kanji ROM. Blocked until real 3DO hardware is available (D13).

## Current implementation choice

Follow `crates/top-machine-tdo/src/pbus.rs` §10: implement CLIO `ADBIO` bit-2 bank-switching at `0x0300_0000` on Green profiles (Opera/MAME consensus), and wire Anvil profiles to also decode `0x0380_0000` when `MADAM+0x44` bit 5 is set once S-3DO-SYS (#433) settles the Anvil memory map.
