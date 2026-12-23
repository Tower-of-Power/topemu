---
system: tdo
component: "Portfolio boot"
question: "Which applications read the ROM filesystem, the second ROM or another part of the console ROM after the disc's own Portfolio has started?"
impact: high
impact_note: "decides which discs a boot-only ROM cannot run"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3814 — What the disc's Portfolio needs from the console ROM

- System — `tdo`
- Impact — high
- Source and contract — [3DO board specification](../../crates/top-core/src/tdo/board.rs), [boot specification](../specs/3do-open-firmware-boot.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Which applications read the ROM filesystem, the second ROM or another part of the console ROM after the disc's own Portfolio has started?

## Why it matters

If discs depend on ROM modules, an open firmware must supply compatible versions of them.

## What the references say

The system side is answered by §6 of the [boot specification](../specs/3do-open-firmware-boot.md) (`official (vendor source)`):

- The kernel calls a resident service table at `0x200` during the whole session. It includes the signature check, so the key is in the ROM's resident part and not in the kernel.
- In disc mode, folios, drivers and tasks come from the boot volume, not from ROM.
- Every disc accepted by stock carries a full kernel, operator and filesystem.

Not answered: what applications themselves read from ROM, such as files under the ROM filesystem or the font in the second ROM. U-1014 asks which modules each ROM holds. Discs whose kernel stock replaces are [U-3886](U-3886-tdo-superseded-disc-kernels.md).

## How it could be settled

Record reads and executed ranges in the ROM area after kernel entry on stock boots. Tabulate them by disc hash and kernel version (survey T2).

## Current implementation choice

Stock firmware provides every module.
