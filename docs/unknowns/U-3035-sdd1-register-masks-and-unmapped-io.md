---
system: snes
component: "S-DD1 registers / I/O"
question: "What do S-DD1 `$4802–$4803` do, which bits of `$4804–$4807` survive readback, and do `$4802–$4803`/`$4808–$480F` return open bus or ROM?"
impact: low
impact_note: "Star Ocean writes `$00` to `$4802–$4803`; Mesen2 vs ares/bsnes diverge on mask and fallthrough"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3035 — S-DD1 `$4802–$4803` purpose, bank register upper-bit readback, and unmapped I/O reads

- System — `snes`
- Impact — low
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

What hardware function (if any) do S-DD1 registers `$4802` and `$4803` serve, which bits of `$4804–$4807` survive readback on real S-DD1 silicon, and what do reads of `$4802–$4803` and `$4808–$480F` return?

## Why it matters

*Star Ocean* initializes `$4802` and `$4803` to `$00` at boot, and diagnostic or homebrew code probing `$4800–$480F` or reading back `$4804–$4807` can observe different bit masks or open-bus versus ROM fallthrough values across emulators.

## What the references say

- Mesen2 (`Core/SNES/Coprocessors/SDD1/Sdd1.cpp:52-80`, pin `20ba206`) retains all 8 bits written to `$4804–$4807` on readback (using bits `[3:0]` for bank selection and bit 7 of `$4805`/`$4807` for mirroring) and forwards reads of `$4802–$4803` and `$4808–$480F` to the console register handler (CPU open bus) (`single-source (Mesen2)`).
- ares (`ares/sfc/coprocessor/sdd1/sdd1.cpp:29-52`, pin `f14ca40`) and bsnes v115 (`bsnes/sfc/coprocessor/sdd1/sdd1.cpp:32-55`, pin `8e80d2f`) mask writes to `$4804–$4807` with `& $8F` (clearing bits `6..4`), alias `$4800–$480F`, and fall through to ROM reads on `$4802–$4803` and `$4808–$480F` (`consensus` within shared lineage).
- MAME 0.289 (`src/devices/bus/snes/sdd1.cpp:474-530`, tag `mame0289`) masks `$4804–$4807` to 3 bits (`& $07`) and ignores bit 7 mirroring.
- Fullsnes (`fullsnes.txt:10641-10642`) lists `$4802–$4803` as unknown (possibly SRAM-related, written `$00` by *Star Ocean* and unused by *Street Fighter Alpha 2*).

## How it could be settled

Run a cartridge probe on a real `SHVC-LN3B-01` and `SHVC-1N0N-01` PCB writing `$FF` to `$4802–$4807`, reading back `$4800–$480F` after priming CPU open bus with a known byte, and checking whether non-zero `$4802–$4803` writes affect SRAM enable or ROM decode.

## Current implementation choice

Follow Mesen2 per D1 (`single-source (Mesen2)`): store and read back full 8-bit values on `$4804–$4807` (decoding bits `[3:0]` as bank and bit 7 on `$4805`/`$4807` as mirror enable), ignore writes to `$4802–$4803`, and forward reads of `$4802–$4803` and `$4808–$480F` to CPU open bus.
