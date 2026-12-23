---
system: jag
component: "GameDrive GDBIOS block"
question: "Is an entry of the GDBIOS function table code that the caller jumps into, or an address or offset that the caller loads first?"
impact: high
impact_note: "every GameDrive program that calls the stand-in block"
filed_from: "[GDBIOS stand-in](../../crates/top-cart/src/gamedrive/gdbios.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3500 — GameDrive GDBIOS table entry

- **Question** — Is an entry of the GDBIOS function table code that the caller jumps into, or an address or offset that the caller loads first?
- **Why it matters** — TopEmu hands out a block of its own. With the wrong form every call goes astray.
- **What the references say** — The specification gives "entry of function N" at +4 × N, says that the caller puts the block address in A6 and calls the entry, and does not say which form it has. Four bytes hold exactly one `BRA.W`, and the block runs wherever the program puts it, so an absolute address cannot be stored in it (`inference`).
- **How it could be settled** — A specification author, who may read the published bindings, checks the call sequence there. No measurement is needed.
- **Current implementation choice** — In `gamedrive::gdbios`: code, a `BRA.W` to the function.
