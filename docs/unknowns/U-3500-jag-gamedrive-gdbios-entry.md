---
system: jag
component: "GameDrive GDBIOS block"
question: "Is an entry of the GDBIOS function table code that the caller jumps into, or an address or offset that the caller loads first?"
impact: resolved
impact_note: "answered by the published bindings; only a real block could still differ"
filed_from: "[GDBIOS stand-in](../../crates/top-cart/src/gamedrive/gdbios.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3500 — GameDrive GDBIOS table entry

- **Question** — Is an entry of the GDBIOS function table code that the caller jumps into, or an address or offset that the caller loads first?
- **Why it matters** — TopEmu hands out a block of its own. With the wrong form every call goes astray.
- **What the references say** — Settled. The maker's bindings jump to the address of the entry itself, block + 4 × N, and never load a pointer from it (`RetroHQ/JagGD@8b00d9e219f926b55b8e8f09adebefe82c47e594`, `gdbios_bindings.s:49-60`, `official`). An entry is code.
- **How it could be settled** — Nothing is left to settle for programs. A dump of a real block would show the instruction it uses there.
- **Current implementation choice** — In `gamedrive::gdbios`: code, a `BRA.W` to the function.
