---
system: a7800
component: "BIOS overlay"
question: "Does the overlay cover `$8000` or `$C000` upward, and what reads below the NTSC ROM?"
impact: low
impact_note: "no BIOS start-up dependence seen"
filed_from: "[Atari 7800 board specification](../../crates/top-core/src/a7800/board.rs) (S-A78-BUS #577) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1820 — BIOS window size and NTSC fill

- **Question** — While `INPTCTRL` bit 2 is clear, does the BIOS overlay `$8000-$FFFF` or only `$C000-$FFFF`, and what does an NTSC console read below its 4 KiB ROM (`$F000`)?
- **Why it matters** — A test or tool that reads that range with the BIOS mapped sees a different byte, and a cartridge could be hidden or visible there.
- **What the references say** — The Software Guide, the control-register page by Dan Boris and the MiSTer core describe a select over `$8000-$FFFF`. A7800 and MAME map the overlay at `$C000-$FFFF`, and MAME marks the size as unverified. With their ROM loading `$C000-$EFFF` reads `$FF` on NTSC. Neither BIOS was seen to read `$8000-$BFFF` of its own ROM during start-up. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — On hardware, run code from RAM with the BIOS mapped and dump `$8000-$EFFF` with and without a cartridge that drives known bytes there.
- **Current implementation choice** — A7800: overlay reads in `$C000-$FFFF`, cartridge at `$8000-$BFFF`, `$FF` below the NTSC ROM.
