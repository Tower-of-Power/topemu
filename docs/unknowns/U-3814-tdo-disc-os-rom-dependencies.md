---
system: tdo
component: "Portfolio boot"
question: "Which ROM-resident modules, tables or keys does a disc-supplied Portfolio kernel use, and how many discs run on the ROM kernel instead?"
impact: high
impact_note: "separates a boot loader from writing a whole operating system"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3814 — What the disc's Portfolio needs from the console ROM

- System — `tdo`
- Impact — high
- Source and contract — [3DO board specification](../../crates/top-core/src/tdo/board.rs), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which ROM-resident modules, tables or keys does a disc-supplied Portfolio kernel use, and how many discs run on the ROM kernel instead?

## Why it matters

If discs depend on ROM modules, an open firmware must supply compatible versions of them.

## What the references say

Board note 11 says that disc and ROM ownership varies. The [Portfolio debugging specification](../specs/3do-portfolio-os-debug.md) lists a flag for a ROM kernel booted over CD and an `RSACheck` kernel call, without saying where the key comes from. U-1014 asks which modules each ROM holds.

## How it could be settled

Record ROM reads and executed ROM ranges after kernel entry on stock boots. Tabulate them by disc hash and kernel version.

## Current implementation choice

Stock firmware provides every module.
