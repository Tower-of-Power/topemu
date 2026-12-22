---
system: nes
component: "Family BASIC Keyboard (`HVC-007`)"
question: "Does `OUT2 = 0` allow `OUT1` falling edges to step the `CD4017` row counter, what wins on simultaneous `OUT0`/`OUT1` edges, and what is the cold power-on row?"
impact: low
impact_note: "non-standard scan loops, tape saves, and cold-boot probes"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1176 — Family BASIC Keyboard (`HVC-007`) `OUT2 = 0` row-clock gating and power-on state

- System — `nes`
- Impact — low
- Source keys and contract — Family BASIC Keyboard, Data Recorder and Famicom 3D System (`crates/top-io/src/nes_famibasic.rs`), `S-NES-FAMIBASIC` #862, M-NES epic #353

## Question

On physical `HVC-007` hardware (`CD4017` decade counter, `CD4019` selector, and `CD4069` inverters), does clearing `OUT2 = 0` allow `OUT1` falling edges (`1 -> 0`) to keep stepping the row counter or inhibit the clock, what happens if `OUT0` releases (`1 -> 0`) on the same `$4016` write that drops `OUT1` (`1 -> 0`), and what row index does the `CD4017` power up in before software pulses `OUT0 = 1`?

## Why it matters

Tape-save routines toggle `OUT0` while holding `OUT2 = 0`, and non-standard keyboard polling routines or cold-boot probes can toggle `OUT1` while `OUT2 = 0`, release `OUT0` simultaneously with an `OUT1` edge, or sample `$4017` before issuing a `$05` reset write.

## What the references say

Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`: `Core/NES/Input/FamilyBasicKeyboard.h:9-11,103-117`) and ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`: `ares/fc/expansion/family-keyboard/family-keyboard.hpp:28-30`, `family-keyboard.cpp:220-227`) both initialize `row = 0`, `column = 0`, and `enabled = false` at power-on, increment `row = (row + 1) % 10` on any `OUT1` `1 -> 0` falling edge unconditionally even when `OUT2 = 0`, and apply `if (OUT0 == 1) row = 0` after the edge check (`consensus`). By contrast, the unlicensed Subor keyboard (`Core/NES/Input/SuborKeyboard.h:115-128`) gates row advancement on `OUT2 == 1`. No logic-analyzer capture of `HVC-007` `CD4017` pins during `OUT2 = 0` or simultaneous `OUT0`/`OUT1` falling transitions is archived here.

## How it could be settled

Probe `HVC-007` on a Famicom by issuing `OUT1` toggles with `OUT2 = 0` followed by enabling `OUT2 = 1` without resetting `OUT0`, testing simultaneous `$03 -> $00` (`OUT0` and `OUT1` falling together), and observing the first `$4017` scan after cold power-on across multiple power cycles.

## Current implementation choice

Follow the Mesen2 and ares consensus: initialize `row = 0`, `column = 0`, `enabled = false` at power-on; increment `row = (row + 1) % 10` on every `OUT1` `1 -> 0` transition regardless of `OUT2`; and apply `row = 0` whenever `OUT0 == 1` after the falling-edge check.
