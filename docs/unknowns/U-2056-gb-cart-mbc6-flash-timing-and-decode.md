---
system: gb
component: "MBC6 flash"
question: "On `DMG-A32-01` (*Net de Get*), what are the exact `FLASH_WP` decode mask, `MX29F008TC-14` erase/program cycle counts and toggle bits, and power-on bank states?"
impact: low
impact_note: "Only *Net de Get* uses MBC6; flash polling and `/WP` gating affect flash writes."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2056 — MBC6 Macronix flash timings, `/WP` decode width and status toggle bits

- System — `gb`
- Impact — low
- Source keys and contract — MBC6 specification (`crates/top-core/src/gb/cart/mbc6.rs`), R-CART #762, M-GB epic #742

## Question

On the physical `DMG-A32-01` MBC6 board (*Net de Get*): (1) what is the exact address decode mask for `FLASH_WP` (`$1000–$13FF` vs `$1000–$1FFF`), (2) what are the real cycle durations and status-polling toggle bits (`DQ6`/`DQ7`) during Macronix `MX29F008TC-14` sector erase, chip erase and 128-byte page program, and (3) what is the power-on state of Bank A / Bank B?

## Why it matters

Only one commercial game (*Net de Get: Minigame @ 100*) uses MBC6; flash download/write verification and homebrew flash tools depend on accurate status polling and `/WP` gating.

## What the references say

Pan Docs (`src/MBC6.md:62-178`, single-source via endrift & `iceboy`) documents the complete command sequences, `$1000` `/WP` control, 128-byte page programming, 256-byte hidden region, non-volatile sector-0 protection, and status bits (`$80` ready, `$10` timeout, `$02` sector-0 protect), without giving exact cycle counts. SameBoy does not implement MBC6; mGBA (`mbc/mbc.c:252-337`) decodes `$1000–$13FF` and resets ROM half-banks to 2 and 3; ares (`board/mbc6.cpp:69-72`) decodes `$1000–$1FFF` and resets half-banks to 0; neither mGBA nor ares implements flash writes.

## How it could be settled

Probe a physical *Net de Get* cartridge with a cartridge reader / logic analyzer to measure `$1000–$1FFF` mirroring, power-on bank registers, and `MX29F008TC-14` busy timing and status reads.

## Current implementation choice

Decode `FLASH_WP` across `$1000–$1FFF`, reset ROM half-banks A/B to `2`/`3` and RAM half-banks A/B to `0`/`0`, and implement the Pan Docs `MX29F008TC-14` command state machine returning ready (`$80`) status deterministically.

## CART2 implementation findings

The command table describes a final write to the last address but leaves the
write cadence and cross-page behavior open. The core commits on a repeated
write to the last buffered address, treats `$F0` as a command reset, and
rejects a page change during programming. Erase and program reach ready
status immediately. The implementation uses the full `$1000–$1FFF` window
for the write-protect pin and reports its effective protection in the ready
status byte. All of these choices need a hardware trace.
