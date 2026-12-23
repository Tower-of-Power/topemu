---
system: md
component: "Cartridge save RAM"
question: "What select mask, lane, write-protect and power-up bytes does each measured SRAM or FRAM board use?"
impact: medium
impact_note: wrong lane or mirror corrupts saves
---
# U-0161 — SRAM and FRAM aperture, lanes and power-up

- System: `md`
- Component: Cartridge save RAM
- Impact: **medium** — wrong lane or mirror corrupts saves and can hide ROM
- Source keys: Sega Genesis Software Manual, 1991, external-RAM bitfield (`official`); Bulletin #20 backup window (`official`); Genesis-Plus-GX and jgenesis save models (`single-source`); Ramtron FM1808 data sheet (`official` for the named part).

## Question

For measured retail boards, what select and mirror masks, mixed-lane values, write-protect polarity and power-up bytes does each SRAM or FRAM actually use?

## Why it matters

The header encodes odd, even or both lanes, and the bulletin allows 256 Kbit of backup in the 64 KiB window at `$200000–$20FFFF`. Emulators then clip that window to 64 KiB, to a header range, or mirror it through the upper 2 MiB. FRAM adds a per-cycle chip-enable edge that SRAM does not need. A generic rule copied from one emulator will fail the other boards.

## What the references say

- **1991 software manual** — `$1B2` bits 4–3 select word, serial, even or odd; `$1B3` bits 7–5 select SRAM versus EEPROM (`official`). The manual does not give the physical mirror mask.
- **Bulletin #20** — D0 selects RAM after `$200000`, D1 set protects writes, example window is `$200000–$20FFFF` (`official`).
- **Emulators** — Genesis Plus GX uses a 64 KiB overlay and comments on a wider mirror. jgenesis uses the header range and ignores D1 (`single-source`). No retail power-up pattern was measured (`unknown`).

## How it could be settled

Probe odd, even, word, always-on and gated boards. Write complementary values on the two lanes, walk past the header end, and compare the array across warm reset and a power cycle. On a FRAM board, capture `/CE` and the cycle time.

## Current implementation choice

The current choice is implemented in `crates/top-cart/src/board.rs` (`ParallelSave`).

Six images with a wrong or missing header take their RAM size from BlastEm and
ares, which agree. Those are the SRAM rows of `docs/specs/md/board-profiles.csv`
with the source key `BE`. Their boards still need an inspection.
