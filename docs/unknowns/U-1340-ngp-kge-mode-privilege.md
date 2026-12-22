---
system: ngp
component: "K2GE mode write protection"
question: "What hardware grants MODE writes and resets the lock?"
impact: high
impact_note: game palette mode selection
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1340 · K2GE mode write protection

**Question.** Which bus or CPU state grants writes to `$87E2`, and what are the access,
reset and readback rules of the reported `$87F0` gate?

**Why it matters.** Ordinary game code can attempt a mode write. A false grant switches the
output to the wrong palette bank.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK reserves MODE writes for privileged software and documents a BIOS mode service (official
[2], [5]). ares gates on a PC in BIOS space and leaves `$87F0` unmapped ([7],
`cpu/cpu.hpp:35–44`, `kge/memory.cpp:174–178`). MAME requires `$AA` at `$87F0` ([8],
`k1ge.cpp:91–95,123–128`). NeoPop's map also mentions a `$55` lock value ([11]). Mednafen models
no gate ([9], `gfx.cpp:298`). The Color BIOS writes `$AA` to `$87F0`, sets MODE, then
writes `$55` ([12], quirk 10).

**Current choice.** Use the ares BIOS-PC proxy for MODE pending hardware evidence. The supported
software interface is `VECT_GEMODESET`.

**Experiment.** Observe the stock BIOS service's bus accesses. Compare cartridge writes and
controlled writes using the same address, CPU register bank and gate values across multiple
Color units.

See also [U-1334](U-1334-ngp-k2ge-mode-privilege.md).
