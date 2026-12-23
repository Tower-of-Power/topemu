---
system: a8
component: "RAM expansions"
question: "Which motherboards can carry the 320, 576 and 1088 KiB upgrade kits?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "decode tables (issue #1834)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3304 — Host boards of the Atari RAM upgrade kits

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — On which boards were the RAMBO and COMPY upgrades built or
documented, and does any of them work on a 600XL or a 400/800?

**Why it matters** — It decides which model and size combinations a launch
accepts.

**What the references say** — The
[board specification](../../crates/top-machine-a8/src/lib.rs) gives the
decode of each upgrade but no list of host boards.

**How it could be settled** — Installation documentation of each kit, or
identified modified machines.

**Current implementation choice** — Accept the 800XL, 65XE, 800XE, 130XE
and XEGS, which have the MMU and 64 KiB of base RAM. Refuse the 400, 800
and 600XL with `InvalidRamProfile`.
