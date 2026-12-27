---
system: odyssey2
component: "Thomson EF9340 / EF9341"
question: "How many clock cycles does each EF9341 mailbox transfer keep BUSY asserted, and how does the EF9340 internal display timing align with the Videopac+ G7400 external sync?"
impact: medium
impact_note: "polling loops and mid-frame register updates on G7400 / Jopac"
filed_from: "[EF9340/EF9341 specification](../../crates/top-ef934x/src/lib.rs) (issue #2882)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4206 — EF9340/EF9341: `BUSY` duration and internal display timing

- **Question** — How long does the EF9341 command status bit 7 (`BUSY`) stay high after each command or data transfer on `TB`, what is the exact execution cycle count of each command, and how does the EF9340 internal scanline timing behave when driven by external sync on the G7400?
- **Why it matters** — Software polling `BUSY` before issuing the next mailbox operation could observe different timing than real silicon, and mid-frame writes to `R`, `Y0` or page RAM depend on the exact beam position.
- **What the references say** — The Thomson-EFCIS EF9340/EF9341 data sheet is cited as background in `docs/research/odyssey2/README.md` §2.11, but its cycle timing tables have not yet been extracted (`unknown`). [MAME's `ef9340_1.cpp`](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/ef9340_1.cpp) completes every transfer immediately with `busy` cleared before returning and notes both `BUSY` timing and internal display timing as open TODO items (`single-source (MAME)`).
- **How it could be settled** — Extracting the timing tables from the EF9340/EF9341 data sheet and measuring `BUSY` duration and sync alignment on a Videopac+ G7400 or Minitel unit.
- **Current implementation choice** — `top-ef934x` clears `busy` immediately at the end of each mailbox write or read and renders scanlines on demand when the caller advances `vpos` (`single-source (MAME)`).
