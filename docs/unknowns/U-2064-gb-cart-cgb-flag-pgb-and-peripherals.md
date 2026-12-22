---
system: gb
component: "CGB flag & fact table"
question: "What exact hardware behaviour occurs for non-standard `$0143` PGB modes (`$88`/`$8C`), and which licensed retail cartridges beyond Pocket Camera support Printer or Link Cable?"
impact: low
impact_note: "Edge-case `$0143` test ROMs and completing `printer`/`link` tags in `fact_table.tsv`."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2064 — CGB header `$0143` PGB modes (`$88`/`$8C`) and incomplete retail printer/link metadata

- System — `gb`
- Impact — low
- Source keys and contract — Cartridge header (`crates/top-core/src/gb/cart/mod.rs`) and resolver/fact table (`crates/top-cart/src/gb/mod.rs`), R-CART #762, M-GB epic #742

## Question

(1) On real CGB/AGB silicon, what exact hardware behaviour occurs when cartridge header `$0143` has bit 7 and bit 3 set (e.g. `$88` PGB1 or `$8C` PGB2) and the boot ROM writes that byte verbatim to `KEY0`/`SYS` (`$FF4C`), beyond disabling CGB mode and keeping `OPRI` writable? (2) Which licensed GB/GBC retail cartridges beyond Pocket Camera support the Game Boy Printer or Link Cable, given that public CC0 software lists do not carry complete per-title `printer`/`link` attributes?

## Why it matters

(1) Ensures accurate handling of test ROMs and edge-case headers with non-standard `$0143` bytes. (2) Completes peripheral metadata (`printer`, `link`) in `crates/top-cart/src/gb/fact_table.tsv` for UI badges and peripheral auto-attachment.

## What the references say

Pan Docs (`src/CGB_Registers.md:145-167`, single-source) notes that `KEY0`/`SYS` bit 3 ("PGB mode") is poorly researched and appears related to external LCD driving, while `OPRI` remains writable before `STOP`. SameBoy (`Core/memory.c:1449,1633-1638`) sets `cgb_mode = !(value & 0xC)` and keeps `OPRI` writable when `KEY0 & 8 != 0`, commenting that the real contents of `KEY0` are not completely known. For `fact_table.tsv`, MAME 0.289 `gameboy.xml` and `gbcolor.xml` (CC0-1.0) record `rumble`, `rtc`, `sgb`, `camera`, `tilt`, `ir`, `speaker`, and `flash1m`, but do not tag general retail `printer` or `link` support.

## How it could be settled

(1) Hardware probing of `KEY0 = $88` and `$8C` on CGB-0..E and AGB consoles (PPU pin output, `OPRI` writes, `STOP` behaviour). (2) A clean-room hardware/manual survey of retail GB/GBC titles for Game Boy Printer and Link Cable support to populate `printer` and `link` tokens in `fact_table.tsv`.

## Current implementation choice

Classify `$0143` bytes with bit 7 set other than `$80`/`$C0` as `NonStandardBit7(raw)`, follow SameBoy's `KEY0` bit 2/3 handling (`cgb_mode = !(raw & 0xC)`), and leave general retail `printer`/`link` tags unpopulated in `fact_table.tsv` (marking `printer` on verified Pocket Camera rows) rather than guessing.
