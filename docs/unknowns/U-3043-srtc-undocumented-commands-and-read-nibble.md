---
system: snes
component: "Sharp S-RTC protocol"
question: "What do undocumented S-RTC commands (`$01–$03`, `$05–$0C`, `$0F`) do, does `$04` zero the time, what occupies `$2800[7:4]`, and how does post-index-12 read wrap?"
impact: low
impact_note: "Daikaijuu Monogatari II uses `$0E/$04/$0D/$00`; FXPAK diverges on `$04` and read wrap"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3043 — Sharp S-RTC undocumented commands, `$04` clear semantics, `$2800` upper bits, and read wrap

- System — `snes`
- Impact — low
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

What do undocumented Sharp S-RTC command nibbles (`$01–$03`, `$05–$0C`) and `$0F` do on physical silicon, does command `$04` actually zero the internal time registers or only enter idle/configure mode, what occupies the upper nibble `[7:4]` when reading `$2800` (`0` vs CPU open bus), and does reading past nibble 12 emit one `$0F` marker or two before restarting at nibble 0?

## Why it matters

*Daikaijuu Monogatari II* sends `$0E, $04, $0D, $0E, $00, <12 nibbles>, $0D` when setting the clock and masks `$2800` with `& $0F`; tests or homebrew that issue `$04` without immediately setting time, inspect upper bits of `$2800`, or read continuously across 14+ bytes depend on these exact transitions.

## What the references say

- Mesen2 (`20ba206`) does not implement S-RTC.
- ares (`ares/sfc/coprocessor/sharprtc/sharprtc.cpp:47-123`, pin `f14ca40`), bsnes v115 (`bsnes/sfc/coprocessor/sharprtc/sharprtc.cpp:52-125`, pin `8e80d2f`), and MAME 0.289 (`src/devices/bus/snes/rom21.cpp:178-256`, tag `mame0289`) treat `$0F` as a no-op, return `0` in upper bits `[7:4]` of `$2800`, zero all time fields and enter `Ready` on command `$04`, enter `Ready` on unknown commands, and on read at `index > 12` return `$0F` and reset `index = -1` (meaning the next read at `index == -1` also returns `$0F` before nibble 0) (`consensus` within shared bsnes lineage).
- FXPAK v1.12.0 (`verilog/sd2snes_base/srtc.v:79-175`, pin `d3cf84b`) enters idle on command `$04` without zeroing the time registers, latches live time when reading at pointer `15` (returning `$0F`), and jumps pointer `13 -> 15` (returning `$0F` at 13 as well).
- Fullsnes (`fullsnes.txt:11314-11335`) notes that `$2800[7:4]` may carry open bus, `$04` may be a configuration command (such as 24-hour mode), and other commands (alarms, interrupts, battery-low flags) remain undocumented.

## How it could be settled

Run a command-probe test ROM on a real `SHVC-LJ3R-01` (*Daikaijuu Monogatari II*) cartridge: prime CPU open bus before reading `$2800`, issue `$0E, $04, $0D` without a subsequent write to observe whether time is cleared, read 30 consecutive bytes from `$2800` to observe the exact `$0F` cadence, and probe commands `$01–$0C` and `$0F`.

## Current implementation choice

Follow the ares/bsnes/MAME consensus baseline: `$04` clears time fields and enters `Ready`, `$0F` is a no-op, unknown commands enter `Ready`, `$2800[7:4]` reads `0`, and `index > 12` returns `$0F` and resets `index = -1`.
